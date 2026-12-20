//! USB Host on the ESP32-S31's USB OTG high-speed port, through the ESP-IDF
//! USB Host Library (`espressif/usb`).
//!
//! The library's own events are handled on a separate thread. This module is
//! one client of the library: it opens each new device and logs its
//! descriptors. It keeps a device with a printer interface open until it is
//! disconnected, and closes any other device right away. Hub support
//! (`CONFIG_USB_HOST_HUBS_SUPPORTED`) is off, so only one device can be
//! attached.

use core::ffi::c_void;
use core::{mem, ptr, slice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use esp_idf_svc::hal::delay::BLOCK;
use esp_idf_svc::sys::{self, esp, EspError};
use prentio_firmware::descriptor;

/// Devices kept open at a time: one, on the root port.
const MAX_DEVICES: usize = 1;
/// Client events the library can queue for this client.
const EVENT_QUEUE_LEN: usize = 4;
const LIBRARY_THREAD_STACK_SIZE: usize = 4096;

/// Installs the USB Host Library and handles devices. Returns only on error,
/// after uninstalling the library.
pub fn run() -> Result<(), EspError> {
    // Declared first, so dropped after the client: the library can only be
    // uninstalled once the client has deregistered.
    let _library = Library::install()?;
    Client::register()?.run()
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
    let mut freeing = false;
    loop {
        let mut flags = 0;
        if let Err(err) = esp!(unsafe { sys::usb_host_lib_handle_events(BLOCK, &mut flags) }) {
            log::error!("USB: library event handling stopped: {err}");
            return;
        }
        if flags & sys::USB_HOST_LIB_EVENT_FLAGS_NO_CLIENTS != 0 {
            log::debug!("USB: no clients");
        }
        if flags & sys::USB_HOST_LIB_EVENT_FLAGS_ALL_FREE != 0 {
            log::debug!("USB: all devices freed");
            if freeing {
                return;
            }
        }
        if stop.load(Ordering::Acquire) && !freeing {
            freeing = true;
            match esp!(unsafe { sys::usb_host_device_free_all() }) {
                Ok(()) => return,
                // Freed once closed: wait for ALL_FREE.
                Err(err) if err.code() == sys::ESP_ERR_NOT_FINISHED => {}
                Err(err) => {
                    log::error!("USB: cannot free devices: {err}");
                    return;
                }
            }
        }
    }
}

/// Events recorded by [`client_event`], handled after
/// `usb_host_client_handle_events` returns.
struct Events {
    new: [u8; EVENT_QUEUE_LEN],
    new_len: usize,
    // The library reports a device gone only once, and only if it is open, so
    // this cannot overflow.
    gone: [sys::usb_device_handle_t; MAX_DEVICES],
    gone_len: usize,
    dropped: usize,
}

impl Events {
    const fn new() -> Self {
        Self {
            new: [0; EVENT_QUEUE_LEN],
            new_len: 0,
            gone: [ptr::null_mut(); MAX_DEVICES],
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

struct Device {
    handle: sys::usb_device_handle_t,
    address: u8,
    vid: u16,
    pid: u16,
}

struct Client {
    handle: sys::usb_host_client_handle_t,
    /// Shared with [`client_event`]; only accessed outside
    /// `usb_host_client_handle_events`.
    events: *mut Events,
    devices: [Option<Device>; MAX_DEVICES],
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
            handle,
            events,
            devices: [const { None }; MAX_DEVICES],
        })
    }

    fn run(mut self) -> Result<(), EspError> {
        loop {
            esp!(unsafe { sys::usb_host_client_handle_events(self.handle, BLOCK) })?;
            let events = mem::replace(unsafe { &mut *self.events }, Events::new());
            // Gone first, so that a device replaced in the same round gets
            // its slot back.
            for &handle in &events.gone[..events.gone_len] {
                self.remove(handle);
            }
            for &address in &events.new[..events.new_len] {
                self.add(address);
            }
            if events.dropped > 0 {
                log::warn!("USB: {} events dropped, queue full", events.dropped);
            }
        }
    }

    fn add(&mut self, address: u8) {
        let Some(slot) = self.devices.iter().position(Option::is_none) else {
            log::warn!("USB: device {address} ignored, {MAX_DEVICES} already open");
            return;
        };
        let mut handle = ptr::null_mut();
        if let Err(err) =
            esp!(unsafe { sys::usb_host_device_open(self.handle, address, &mut handle) })
        {
            log::warn!("USB: cannot open device {address}: {err}");
            return;
        }
        match unsafe { inspect(handle, address) } {
            Ok(Some(device)) => self.devices[slot] = Some(device),
            Ok(None) => {
                log::info!("USB: device {address} has no printer interface");
                self.close(handle, address);
            }
            Err(err) => {
                log::warn!("USB: cannot read the descriptors of device {address}: {err}");
                self.close(handle, address);
            }
        }
    }

    fn remove(&mut self, handle: sys::usb_device_handle_t) {
        let device = self
            .devices
            .iter_mut()
            .find(|device| device.as_ref().is_some_and(|d| d.handle == handle))
            .and_then(Option::take);
        match device {
            Some(device) => {
                log::info!(
                    "USB: device {} disconnected ({:04x}:{:04x})",
                    device.address,
                    device.vid,
                    device.pid
                );
                self.close(device.handle, device.address);
            }
            None => log::warn!("USB: unknown device gone"),
        }
    }

    fn close(&self, handle: sys::usb_device_handle_t, address: u8) {
        if let Err(err) = esp!(unsafe { sys::usb_host_device_close(self.handle, handle) }) {
            log::warn!("USB: cannot close device {address}: {err}");
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        for i in 0..MAX_DEVICES {
            if let Some(device) = self.devices[i].take() {
                self.close(device.handle, device.address);
            }
        }
        match esp!(unsafe { sys::usb_host_client_deregister(self.handle) }) {
            // The callback can no longer run.
            Ok(()) => drop(unsafe { Box::from_raw(self.events) }),
            // Leak the events rather than free memory the library may use.
            Err(err) => log::warn!("USB: cannot deregister the client: {err}"),
        }
    }
}

/// Logs the descriptors of a device and returns it if it has a printer
/// interface.
///
/// # Safety
///
/// `handle` is an open device.
unsafe fn inspect(
    handle: sys::usb_device_handle_t,
    address: u8,
) -> Result<Option<Device>, EspError> {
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
    Ok(printer.map(|printer| {
        log::info!(
            "USB: device {address}: printer interface {} alt {}, bulk out {:02x} ({} bytes), bulk in {:02x?}",
            printer.number,
            printer.alternate,
            printer.bulk_out.map_or(0, |e| e.address),
            printer.bulk_out.map_or(0, |e| e.max_packet_size),
            printer.bulk_in.map(|e| e.address),
        );
        Device {
            handle,
            address,
            vid,
            pid,
        }
    }))
}
