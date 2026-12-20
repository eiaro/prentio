//! USB Host on the ESP32-S31's USB OTG high-speed port, through the ESP-IDF
//! USB Host Library (`espressif/usb`).
//!
//! The library's own events are handled on one thread. This firmware's only
//! client of the library runs on another: it opens each new device and logs
//! its descriptors. It keeps a device with a raw printer interface open until
//! it is disconnected, for [`UsbTransportFactory`], and closes any other
//! device right away. Hub support (`CONFIG_USB_HOST_HUBS_SUPPORTED`) is off,
//! so only one device can be attached.

mod transport;

use core::ffi::c_void;
use core::fmt;
use core::{mem, ptr, slice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use esp_idf_svc::hal::delay::{TickType, BLOCK};
use esp_idf_svc::sys::{self, esp, EspError};
use prentio_firmware::recovery::Availability;
use prentio_firmware::{descriptor, usb_request};

use transport::Transfers;
pub use transport::UsbTransportFactory;

/// Client events the library can queue for this client.
const EVENT_QUEUE_LEN: usize = 4;
/// Device addresses read when looking for devices that were not opened.
const MAX_ADDRESSES: usize = 4;
const LIBRARY_THREAD_STACK_SIZE: usize = 4096;
const CLIENT_THREAD_STACK_SIZE: usize = 6144;
/// How often, on shutdown, the library thread waits for devices to be freed.
const FREE_ROUNDS: u32 = 5;
const FREE_ROUND_MS: u64 = 200;
/// How long, on shutdown, the client waits for events between checks for an
/// open transport.
const SHUTDOWN_POLL_MS: u64 = 10;
/// How many polls, on shutdown, recovery may take.
const SHUTDOWN_RECOVERY_ROUNDS: u32 = 100;
/// How often the client retries recovering the printer's transfers.
const RECOVERY_POLL_MS: u64 = 50;

/// Starts USB Host handling on its own thread. Returns the factory for
/// transports to the attached printer, and the thread, which ends only on
/// error, after uninstalling the library.
pub fn start() -> Result<(UsbTransportFactory, JoinHandle<()>), EspError> {
    let (started, result) = mpsc::sync_channel(1);
    let thread = thread::Builder::new()
        .name("usb-client".into())
        .stack_size(CLIENT_THREAD_STACK_SIZE)
        .spawn(move || {
            let library = match Library::install() {
                Ok(library) => library,
                Err(err) => {
                    let _ = started.send(Err(err));
                    return;
                }
            };
            let client = match Client::register() {
                Ok(client) => client,
                Err(err) => {
                    let _ = started.send(Err(err));
                    return;
                }
            };
            let _ = started.send(Ok(UsbTransportFactory::new(Arc::clone(&client.shared))));
            if let Err(err) = client.run() {
                log::error!("USB: client stopped: {err}");
            }
            // The library can only be uninstalled once the client has
            // deregistered.
            drop(library);
        })
        .map_err(|err| {
            log::error!("USB: cannot start the client thread: {err}");
            EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>()
        })?;
    match result.recv() {
        Ok(Ok(factory)) => Ok((factory, thread)),
        Ok(Err(err)) => {
            let _ = thread.join();
            Err(err)
        }
        Err(_) => {
            let _ = thread.join();
            Err(EspError::from_infallible::<{ sys::ESP_FAIL }>())
        }
    }
}

/// The installed USB Host Library and the thread handling its events.
/// Dropping it stops the thread and uninstalls the library.
struct Library {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Library {
    fn install() -> Result<Self, EspError> {
        let config = sys::usb_host_config_t {
            intr_flags: sys::ESP_INTR_FLAG_LEVEL1 as _,
            // The default: the S31's only USB OTG peripheral, which is high-speed.
            peripheral_map: 0,
            ..Default::default()
        };
        esp!(unsafe { sys::usb_host_install(&config) })?;

        let stop = Arc::new(AtomicBool::new(false));
        let spawned = thread::Builder::new()
            .name("usb-lib".into())
            .stack_size(LIBRARY_THREAD_STACK_SIZE)
            .spawn({
                let stop = Arc::clone(&stop);
                move || handle_library_events(&stop)
            });
        match spawned {
            Ok(thread) => Ok(Self {
                stop,
                thread: Some(thread),
            }),
            Err(err) => {
                log::error!("USB: cannot start the library thread: {err}");
                uninstall();
                Err(EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>())
            }
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Err(err) = esp!(unsafe { sys::usb_host_lib_unblock() }) {
            log::warn!("USB: cannot wake the library thread: {err}");
        }
        if let Some(thread) = self.thread.take() {
            if thread.join().is_err() {
                log::error!("USB: the library thread panicked");
            }
        }
        uninstall();
    }
}

fn uninstall() {
    if let Err(err) = esp!(unsafe { sys::usb_host_uninstall() }) {
        log::error!("USB: cannot uninstall the library: {err}");
    }
}

/// Handles library events until `stop` is set, then frees all devices so
/// that the library can be uninstalled. Clients must have closed their
/// devices first.
fn handle_library_events(stop: &AtomicBool) {
    // Rounds left to wait for ALL_FREE, once freeing.
    let mut freeing: Option<u32> = None;
    loop {
        let timeout = match freeing {
            Some(_) => TickType::new_millis(FREE_ROUND_MS).ticks(),
            None => BLOCK,
        };
        let mut flags = 0;
        match esp!(unsafe { sys::usb_host_lib_handle_events(timeout, &mut flags) }) {
            Ok(()) => {}
            Err(err) if err.code() == sys::ESP_ERR_TIMEOUT => {}
            Err(err) => {
                log::error!("USB: library event handling stopped: {err}");
                return;
            }
        }
        if flags & sys::USB_HOST_LIB_EVENT_FLAGS_NO_CLIENTS != 0 {
            log::debug!("USB: no clients");
        }
        if flags & sys::USB_HOST_LIB_EVENT_FLAGS_ALL_FREE != 0 {
            log::debug!("USB: all devices freed");
            if freeing.is_some() {
                return;
            }
        }
        match freeing {
            Some(0) => {
                log::error!("USB: devices not freed, the library stays installed");
                return;
            }
            Some(rounds) => freeing = Some(rounds - 1),
            None if stop.load(Ordering::Acquire) => {
                match esp!(unsafe { sys::usb_host_device_free_all() }) {
                    Ok(()) => return,
                    // Freed once closed: wait for ALL_FREE.
                    Err(err) if err.code() == sys::ESP_ERR_NOT_FINISHED => {
                        freeing = Some(FREE_ROUNDS)
                    }
                    Err(err) => {
                        log::error!("USB: cannot free devices: {err}");
                        return;
                    }
                }
            }
            None => {}
        }
    }
}

/// A library handle. The library's functions may be called from any thread,
/// except where noted.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Handle<T>(T);

// SAFETY: see above; the library synchronizes access to its own objects.
unsafe impl<T> Send for Handle<T> {}
unsafe impl<T> Sync for Handle<T> {}

type ClientHandle = Handle<sys::usb_host_client_handle_t>;
type DeviceHandle = Handle<sys::usb_device_handle_t>;

/// State shared by the client thread and the transports.
struct Shared {
    client: ClientHandle,
    state: Mutex<State>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes the client thread look at the state again.
    fn wake_client(&self) {
        if let Err(err) = esp!(unsafe { sys::usb_host_client_unblock(self.client.0) }) {
            log::warn!("USB: cannot wake the client: {err}");
        }
    }
}

struct State {
    /// The client is shutting down: no new transports.
    stopped: bool,
    printer: Option<Printer>,
}

/// An open device with a raw printer interface.
struct Printer {
    device: DeviceHandle,
    address: u8,
    vid: u16,
    pid: u16,
    serial: Option<StringDescriptor>,
    manufacturer: Option<StringDescriptor>,
    product: Option<StringDescriptor>,
    interface: PrinterInterface,
    /// The transfers: lent to the transport while one is open, and
    /// recovering after it until none is in flight and the interface is
    /// released.
    io: Availability<Transfers>,
    /// Disconnected while not available. The client closes it once it is.
    gone: bool,
}

impl Printer {
    fn serial_eq(&self, serial: &str) -> bool {
        self.serial
            .as_ref()
            .is_some_and(|desc| usb_request::string_eq(desc.bytes(), serial))
    }
}

#[derive(Clone, Copy)]
struct PrinterInterface {
    number: u8,
    alternate: u8,
    bulk_out: descriptor::Endpoint,
    bulk_in: Option<descriptor::Endpoint>,
}

/// A string descriptor cached by the library, valid while its device is open.
struct StringDescriptor(*const sys::usb_str_desc_t);

// SAFETY: the library does not change a cached descriptor.
unsafe impl Send for StringDescriptor {}

impl StringDescriptor {
    fn bytes(&self) -> &[u8] {
        // SAFETY: the descriptor is `bLength` bytes long and lives as long as
        // the open device that owns `self`.
        unsafe { slice::from_raw_parts(self.0.cast::<u8>(), (*self.0).bLength.into()) }
    }
}

impl fmt::Display for StringDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        usb_request::string_chars(self.bytes()).try_for_each(|c| fmt::Write::write_char(f, c))
    }
}

/// Events recorded by [`client_event`], handled after
/// `usb_host_client_handle_events` returns.
struct Events {
    new: [u8; EVENT_QUEUE_LEN],
    new_len: usize,
    // The library reports a device gone only once, and only if it is open.
    // At most one device is open, so this cannot overflow.
    gone: [sys::usb_device_handle_t; 1],
    gone_len: usize,
    dropped: usize,
}

impl Events {
    const fn new() -> Self {
        Self {
            new: [0; EVENT_QUEUE_LEN],
            new_len: 0,
            gone: [ptr::null_mut(); 1],
            gone_len: 0,
            dropped: 0,
        }
    }

    fn push_new(&mut self, address: u8) {
        match self.new.get_mut(self.new_len) {
            Some(slot) => {
                *slot = address;
                self.new_len += 1;
            }
            None => self.dropped += 1,
        }
    }

    fn push_gone(&mut self, handle: sys::usb_device_handle_t) {
        match self.gone.get_mut(self.gone_len) {
            Some(slot) => {
                *slot = handle;
                self.gone_len += 1;
            }
            None => self.dropped += 1,
        }
    }
}

/// Called by the library from within `usb_host_client_handle_events`, on the
/// client's thread.
unsafe extern "C" fn client_event(msg: *const sys::usb_host_client_event_msg_t, arg: *mut c_void) {
    let events = &mut *arg.cast::<Events>();
    let msg = &*msg;
    match msg.event {
        sys::usb_host_client_event_t_USB_HOST_CLIENT_EVENT_NEW_DEV => {
            events.push_new(msg.__bindgen_anon_1.new_dev.address)
        }
        sys::usb_host_client_event_t_USB_HOST_CLIENT_EVENT_DEV_GONE => {
            events.push_gone(msg.__bindgen_anon_1.dev_gone.dev_hdl)
        }
        _ => {}
    }
}

struct Client {
    shared: Arc<Shared>,
    /// Shared with [`client_event`]; only accessed outside
    /// `usb_host_client_handle_events`.
    events: *mut Events,
    /// A device was not opened because the printer slot was taken.
    rescan: bool,
}

impl Client {
    fn register() -> Result<Self, EspError> {
        let events = Box::into_raw(Box::new(Events::new()));
        let config = sys::usb_host_client_config_t {
            is_synchronous: false,
            max_num_event_msg: EVENT_QUEUE_LEN as _,
            flags: Default::default(),
            __bindgen_anon_1: sys::usb_host_client_config_t__bindgen_ty_2 {
                async_: sys::usb_host_client_config_t__bindgen_ty_2__bindgen_ty_1 {
                    client_event_callback: Some(client_event),
                    callback_arg: events.cast(),
                },
            },
        };
        let mut handle = ptr::null_mut();
        if let Err(err) = esp!(unsafe { sys::usb_host_client_register(&config, &mut handle) }) {
            drop(unsafe { Box::from_raw(events) });
            return Err(err);
        }
        Ok(Self {
            shared: Arc::new(Shared {
                client: Handle(handle),
                state: Mutex::new(State {
                    stopped: false,
                    printer: None,
                }),
            }),
            events,
            rescan: false,
        })
    }

    fn handle(&self) -> sys::usb_host_client_handle_t {
        self.shared.client.0
    }

    /// Handles client events, and transfer completions, until an error.
    /// `usb_host_client_handle_events` must only be called on this thread.
    fn run(mut self) -> Result<(), EspError> {
        loop {
            // While recovering, also wake up to retry what has no event:
            // halting, flushing and releasing.
            let timeout = if self.recovering() {
                TickType::new_millis(RECOVERY_POLL_MS).ticks()
            } else {
                BLOCK
            };
            match esp!(unsafe { sys::usb_host_client_handle_events(self.handle(), timeout) }) {
                Err(err) if err.code() != sys::ESP_ERR_TIMEOUT => return Err(err),
                _ => {}
            }
            let events = mem::replace(unsafe { &mut *self.events }, Events::new());
            // Gone first, so that a device replaced in the same round gets
            // its slot back.
            for &handle in &events.gone[..events.gone_len] {
                self.remove(Handle(handle));
            }
            for &address in &events.new[..events.new_len] {
                self.add(address);
            }
            if events.dropped > 0 {
                log::warn!("USB: {} events dropped, queue full", events.dropped);
            }
            self.recover();
            self.reap();
        }
    }

    fn recovering(&self) -> bool {
        self.shared
            .lock()
            .printer
            .as_ref()
            .is_some_and(|p| p.io.is_recovering())
    }

    /// Retries the recovery of the printer's transfers, without blocking:
    /// their callbacks run on this thread.
    fn recover(&self) {
        let mut state = self.shared.lock();
        let Some(printer) = state.printer.as_mut() else {
            return;
        };
        let Some(recovery) = printer.io.take_recovery() else {
            return;
        };
        let address = printer.address;
        // Lent meanwhile, so no transport can take it.
        drop(state);
        let recovered = recovery.step();
        if recovered.is_ok() {
            log::info!("USB: device {address} recovered");
        }
        match self.shared.lock().printer.as_mut() {
            Some(printer) => printer.io.restore(recovered),
            // Not reached: only this thread removes the printer.
            None => mem::forget(recovered),
        }
    }

    fn add(&mut self, address: u8) {
        if let Some(printer) = &self.shared.lock().printer {
            log::warn!(
                "USB: device {address} ignored until device {} is closed",
                printer.address
            );
            self.rescan = true;
            return;
        }
        let mut handle = ptr::null_mut();
        if let Err(err) =
            esp!(unsafe { sys::usb_host_device_open(self.handle(), address, &mut handle) })
        {
            log::warn!("USB: cannot open device {address}: {err}");
            return;
        }
        let device = Handle(handle);
        let printer = match unsafe { inspect(handle, address) } {
            Ok(Some(printer)) => printer,
            Ok(None) => {
                log::info!("USB: device {address} has no raw printer interface");
                self.close(device, address);
                return;
            }
            Err(err) => {
                log::warn!("USB: cannot read the descriptors of device {address}: {err}");
                self.close(device, address);
                return;
            }
        };
        match Transfers::allocate(self.shared.client, device, printer.interface) {
            Ok(transfers) => {
                let mut printer = printer;
                printer.io.restore(Ok(transfers));
                self.shared.lock().printer = Some(printer);
            }
            Err(err) => {
                log::error!("USB: no memory for the transfers of device {address}: {err}");
                self.close(device, address);
            }
        }
    }

    /// Handles a disconnected device.
    fn remove(&mut self, device: DeviceHandle) {
        let mut state = self.shared.lock();
        let Some(printer) = state.printer.as_mut().filter(|p| p.device == device) else {
            log::warn!("USB: unknown device gone");
            return;
        };
        log::info!(
            "USB: device {} disconnected ({:04x}:{:04x})",
            printer.address,
            printer.vid,
            printer.pid
        );
        if !printer.io.is_available() {
            // Its transfers complete with an error, and a transport fails.
            printer.gone = true;
            log::info!(
                "USB: device {} is closed once its transfers are recovered",
                printer.address
            );
        } else if let Some(printer) = state.printer.take() {
            drop(state);
            self.close_printer(printer);
        }
    }

    /// Closes a disconnected printer once it is available again, and then
    /// opens the devices that were ignored meanwhile.
    fn reap(&mut self) {
        let reaped = {
            let mut state = self.shared.lock();
            match state.printer.take() {
                Some(printer) if printer.gone && printer.io.is_available() => Some(printer),
                printer => {
                    state.printer = printer;
                    None
                }
            }
        };
        let closed = reaped.map(|printer| {
            let address = printer.address;
            self.close_printer(printer);
            address
        });
        if self.rescan && closed.is_some() {
            self.rescan = false;
            let mut addresses = [0; MAX_ADDRESSES];
            let mut count = 0;
            if let Err(err) = esp!(unsafe {
                sys::usb_host_device_addr_list_fill(
                    MAX_ADDRESSES as _,
                    addresses.as_mut_ptr(),
                    &mut count,
                )
            }) {
                log::warn!("USB: cannot list devices: {err}");
                return;
            }
            let count = usize::try_from(count).unwrap_or(0).min(MAX_ADDRESSES);
            for &address in addresses[..count].iter().filter(|&&a| Some(a) != closed) {
                self.add(address);
            }
        }
    }

    /// Frees the transfers and closes the device. Only once available: no
    /// transfer in flight, the interface released.
    fn close_printer(&self, printer: Printer) {
        debug_assert!(printer.io.is_available());
        // Before closing: the transfers refer to the device.
        drop(printer.io);
        self.close(printer.device, printer.address);
    }

    fn close(&self, device: DeviceHandle, address: u8) {
        if let Err(err) = esp!(unsafe { sys::usb_host_device_close(self.handle(), device.0) }) {
            log::warn!("USB: cannot close device {address}: {err}");
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        // An open transport fails from now on. Wait until it is dropped and
        // its transfers are recovered, handling events so that they can
        // complete. Recovery gets a bounded time; then the device stays open.
        let mut recovery_rounds = SHUTDOWN_RECOVERY_ROUNDS;
        loop {
            self.recover();
            let mut state = self.shared.lock();
            match state.printer.as_ref() {
                None => break,
                Some(printer) if printer.io.is_available() => {
                    let printer = state.printer.take();
                    drop(state);
                    if let Some(printer) = printer {
                        self.close_printer(printer);
                    }
                    break;
                }
                Some(printer) if printer.io.is_recovering() => {
                    if recovery_rounds == 0 {
                        log::error!(
                            "USB: device {} not recovered, leaving it open",
                            printer.address
                        );
                        break;
                    }
                    recovery_rounds -= 1;
                }
                // Lent to a transport.
                Some(_) => {}
            }
            drop(state);
            let timeout = TickType::new_millis(SHUTDOWN_POLL_MS).ticks();
            if unsafe { sys::usb_host_client_handle_events(self.handle(), timeout) }
                != sys::ESP_ERR_TIMEOUT
            {
                // Also on an error, so that this does not spin.
                thread::sleep(core::time::Duration::from_millis(SHUTDOWN_POLL_MS));
            }
        }
        match esp!(unsafe { sys::usb_host_client_deregister(self.handle()) }) {
            // The callback can no longer run.
            Ok(()) => drop(unsafe { Box::from_raw(self.events) }),
            // Leak the events rather than free memory the library may use.
            Err(err) => log::warn!("USB: cannot deregister the client: {err}"),
        }
    }
}

/// Logs the descriptors of a device and returns it if it has a raw printer
/// interface. The returned printer has no transfers yet.
///
/// # Safety
///
/// `handle` is an open device.
unsafe fn inspect(
    handle: sys::usb_device_handle_t,
    address: u8,
) -> Result<Option<Printer>, EspError> {
    let mut device = ptr::null();
    esp!(sys::usb_host_get_device_descriptor(handle, &mut device))?;
    let device = device.read_unaligned();
    let (vid, pid, class) = (device.idVendor, device.idProduct, device.bDeviceClass);

    let mut config = ptr::null();
    esp!(sys::usb_host_get_active_config_descriptor(
        handle,
        &mut config
    ))?;
    let total_len = config.read_unaligned().wTotalLength;
    // The library holds the whole configuration: `wTotalLength` bytes.
    let config = slice::from_raw_parts(config.cast::<u8>(), total_len.into());

    log::info!("USB: device {address} connected: {vid:04x}:{pid:04x}, class {class:02x}");
    for interface in descriptor::interfaces(config).flatten() {
        log::info!(
            "USB:   interface {} alt {}: class {:02x}/{:02x}/{:02x}, {} endpoints, bulk in {:02x?}, bulk out {:02x?}",
            interface.number,
            interface.alternate,
            interface.class,
            interface.subclass,
            interface.protocol,
            interface.num_endpoints,
            interface.bulk_in.map(|e| e.address),
            interface.bulk_out.map(|e| e.address),
        );
    }

    let printer = descriptor::printer_interface(config).map_err(|err| {
        log::warn!("USB: device {address}: malformed configuration descriptor: {err:?}");
        EspError::from_infallible::<{ sys::ESP_ERR_INVALID_RESPONSE }>()
    })?;
    let Some((interface, bulk_out)) = printer.and_then(|i| Some((i, i.bulk_out?))) else {
        return Ok(None);
    };

    let mut info = sys::usb_device_info_t::default();
    esp!(sys::usb_host_device_info(handle, &mut info))?;
    let string =
        |desc: *const sys::usb_str_desc_t| (!desc.is_null()).then_some(StringDescriptor(desc));
    let serial = string(info.str_desc_serial_num);

    log::info!(
        "USB: device {address}: printer interface {} alt {}, bulk out {:02x} ({} bytes), bulk in {:02x?}",
        interface.number,
        interface.alternate,
        bulk_out.address,
        bulk_out.max_packet_size,
        interface.bulk_in.map(|e| e.address),
    );
    match &serial {
        Some(serial) => log::info!("USB: printer usb://0x{vid:04x}:0x{pid:04x}/{serial}"),
        None => log::info!("USB: printer usb://0x{vid:04x}:0x{pid:04x}, no serial number"),
    }
    Ok(Some(Printer {
        device: Handle(handle),
        address,
        vid,
        pid,
        serial,
        manufacturer: string(info.str_desc_manufacturer),
        product: string(info.str_desc_product),
        interface: PrinterInterface {
            number: interface.number,
            alternate: interface.alternate,
            bulk_out,
            bulk_in: interface.bulk_in,
        },
        // Until its transfers are allocated.
        io: Availability::Lent,
        gone: false,
    }))
}
