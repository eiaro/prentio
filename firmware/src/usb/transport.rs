//! A Prent [`Transport`] over the raw printer interface of the attached
//! printer.
//!
//! A transport submits transfers on its caller's thread. The library
//! completes them on the client thread, from `usb_host_client_handle_events`,
//! where [`transfer_done`] wakes the transport.
//!
//! Ownership: a transfer's DMA buffer belongs to the library from submission
//! until its callback has run. Only then is the buffer read, reused or freed.
//! A bulk transfer that times out is cancelled (halt and flush) and waited
//! for. The library cannot cancel a control transfer: one that times out
//! stays in flight until the device answers or is gone. A transfer that
//! never completes is leaked, never freed.
//!
//! A dropped transport gives the transfers back to the printer, which
//! becomes available for a new transport only once none is in flight and the
//! interface is released ([`Recovery`]). Until then, the client thread
//! retries.
//!
//! A write that times out or fails may have sent some of its data. The
//! transport then refuses further writes, so nothing is sent twice: whether
//! to send again is the caller's decision, with a new transport.

use core::ffi::c_int;
use core::mem::ManuallyDrop;
use core::ops::Range;
use core::time::Duration;
use core::{mem, ptr, slice};
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Instant;

use esp_idf_svc::sys::{self, esp, EspError};
use prent::transport::TransportCapabilities;
use prent::{Connection, Error, Transport, TransportFactory};
use prentio_firmware::recovery::{Recovery, Resources, Unavailable};
use prentio_firmware::usb_request::{self, SETUP_LEN};

use super::{ClientHandle, DeviceHandle, PrinterInterface, Shared, StringDescriptor};

/// OUT buffer: the most print data one `write` accepts.
const OUT_BUFFER_LEN: usize = 4096;
/// IN buffer: whole packets of up to 512 bytes (high-speed bulk).
const IN_BUFFER_LEN: usize = 512;
const CONTROL_BUFFER_LEN: usize = 64;
/// How long to wait for the callback of a cancelled transfer.
const CANCEL_TIMEOUT: Duration = Duration::from_secs(1);

/// Opens transports to the attached printer, for `usb://` connections that
/// name its vendor and product ID, and its serial number if given. One
/// transport can be open at a time.
#[derive(Clone)]
pub struct UsbTransportFactory {
    shared: Arc<Shared>,
}

impl UsbTransportFactory {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }

    /// The attached printer, unless none is attached or it is disconnected.
    pub fn attached(&self) -> Option<AttachedPrinter> {
        let state = self.shared.lock();
        let printer = state
            .printer
            .as_ref()
            .filter(|p| !p.gone && !state.stopped)?;
        let text = |desc: &Option<StringDescriptor>| {
            desc.as_ref()
                .map(ToString::to_string)
                .filter(|text| !text.is_empty())
        };
        Some(AttachedPrinter {
            connection: Connection::Usb {
                vendor_id: printer.vid,
                product_id: printer.pid,
                serial: text(&printer.serial),
            },
            manufacturer: text(&printer.manufacturer),
            product: text(&printer.product),
        })
    }
}

/// An attached printer as Prent sees it: the connection that
/// [`UsbTransportFactory`] opens, and the USB strings that identify it.
pub struct AttachedPrinter {
    pub connection: Connection,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
}

impl TransportFactory for UsbTransportFactory {
    fn open(
        &self,
        connection: &Connection,
        timeout: Duration,
    ) -> Result<Box<dyn Transport>, Error> {
        UsbTransport::open(&self.shared, connection, timeout)
            .map(|transport| Box::new(transport) as Box<dyn Transport>)
            .map_err(Error::Transport)
    }
}

/// The transfers of a printer, allocated once per attached printer.
pub(super) struct Transfers {
    client: ClientHandle,
    device: DeviceHandle,
    interface: PrinterInterface,
    out: Transfer,
    input: Option<Transfer>,
    control: Transfer,
}

impl Transfers {
    pub(super) fn allocate(
        client: ClientHandle,
        device: DeviceHandle,
        interface: PrinterInterface,
    ) -> Result<Self, EspError> {
        Ok(Self {
            client,
            device,
            interface,
            out: Transfer::allocate(OUT_BUFFER_LEN)?,
            input: interface
                .bulk_in
                .map(|_| Transfer::allocate(IN_BUFFER_LEN))
                .transpose()?,
            control: Transfer::allocate(CONTROL_BUFFER_LEN)?,
        })
    }

    /// Cancels the bulk transfers in flight and waits for each.
    fn cancel(&mut self) {
        self.out
            .cancel(self.device, self.interface.bulk_out.address);
        if let (Some(input), Some(endpoint)) = (self.input.as_mut(), self.interface.bulk_in) {
            input.cancel(self.device, endpoint.address);
        }
    }
}

/// Runs on the transport's thread when it is dropped, then on the client
/// thread, which must not block: the callbacks run on it.
impl Resources for Transfers {
    fn settle(&mut self) -> bool {
        let device = self.device;
        let out = self
            .out
            .poll_cancel(device, self.interface.bulk_out.address);
        let input = match (self.input.as_mut(), self.interface.bulk_in) {
            (Some(input), Some(endpoint)) => input.poll_cancel(device, endpoint.address),
            _ => true,
        };
        // Control transfers cannot be cancelled: wait for the device.
        let control = self.control.wait(Duration::ZERO);
        out && input && control
    }

    fn release(&mut self) -> bool {
        match esp!(unsafe {
            sys::usb_host_interface_release(self.client.0, self.device.0, self.interface.number)
        }) {
            Ok(()) => true,
            Err(err) => {
                log::debug!(
                    "USB: cannot release interface {}: {err}",
                    self.interface.number
                );
                false
            }
        }
    }
}

/// Set by [`transfer_done`].
struct Completion {
    done: Mutex<bool>,
    signal: Condvar,
}

/// A library transfer object with its DMA buffer.
struct Transfer {
    raw: *mut sys::usb_transfer_t,
    /// The callback's context. Never freed while the transfer is in flight.
    completion: ManuallyDrop<Box<Completion>>,
    in_flight: bool,
}

// SAFETY: only the owner accesses the transfer, and only while it is not in
// flight; the callback only touches `completion`, which is synchronized.
unsafe impl Send for Transfer {}

impl Transfer {
    fn allocate(len: usize) -> Result<Self, EspError> {
        let mut raw = ptr::null_mut();
        esp!(unsafe { sys::usb_host_transfer_alloc(len, 0, &mut raw) })?;
        let completion = ManuallyDrop::new(Box::new(Completion {
            done: Mutex::new(false),
            signal: Condvar::new(),
        }));
        // SAFETY: `raw` is a new transfer, not in flight.
        unsafe {
            (*raw).callback = Some(transfer_done);
            (*raw).context = ptr::from_ref::<Completion>(&completion).cast_mut().cast();
        }
        Ok(Self {
            raw,
            completion,
            in_flight: false,
        })
    }

    /// The whole buffer, which may be larger than requested. An error while
    /// the transfer is in flight: the library owns the buffer then.
    fn buffer(&mut self) -> io::Result<&mut [u8]> {
        self.idle()?;
        // SAFETY: not in flight, so the buffer is not used by the library.
        Ok(unsafe {
            slice::from_raw_parts_mut((*self.raw).data_buffer, (*self.raw).data_buffer_size)
        })
    }

    fn idle(&self) -> io::Result<()> {
        if self.in_flight {
            return Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                "USB transfer still in flight",
            ));
        }
        Ok(())
    }

    /// Submits the first `len` bytes of the buffer to a bulk endpoint.
    fn submit(&mut self, device: DeviceHandle, endpoint: u8, len: usize) -> io::Result<()> {
        self.prepare(device, endpoint, len)?;
        esp!(unsafe { sys::usb_host_transfer_submit(self.raw) }).map_err(io_error)?;
        self.in_flight = true;
        Ok(())
    }

    /// Submits a control request: its setup packet, then `len` bytes of data.
    fn submit_control(
        &mut self,
        client: sys::usb_host_client_handle_t,
        device: DeviceHandle,
        setup: [u8; SETUP_LEN],
        len: usize,
    ) -> io::Result<()> {
        self.buffer()?
            .get_mut(..SETUP_LEN)
            .ok_or(io::ErrorKind::InvalidInput)?
            .copy_from_slice(&setup);
        self.prepare(device, 0, SETUP_LEN + len)?;
        esp!(unsafe { sys::usb_host_transfer_submit_control(client, self.raw) })
            .map_err(io_error)?;
        self.in_flight = true;
        Ok(())
    }

    fn prepare(&mut self, device: DeviceHandle, endpoint: u8, len: usize) -> io::Result<()> {
        if len > self.buffer()?.len() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: not in flight (checked by `buffer`).
        let transfer = unsafe { &mut *self.raw };
        transfer.device_handle = device.0;
        transfer.bEndpointAddress = endpoint;
        transfer.num_bytes = c_int::try_from(len).map_err(|_| io::ErrorKind::InvalidInput)?;
        transfer.actual_num_bytes = 0;
        Ok(())
    }

    /// Waits up to `timeout` for an in-flight transfer to complete. Returns
    /// whether it is no longer in flight.
    fn wait(&mut self, timeout: Duration) -> bool {
        if !self.in_flight {
            return true;
        }
        let done = self
            .completion
            .done
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (mut done, _) = self
            .completion
            .signal
            .wait_timeout_while(done, timeout, |done| !*done)
            .unwrap_or_else(PoisonError::into_inner);
        if *done {
            *done = false;
            self.in_flight = false;
        }
        !self.in_flight
    }

    /// The number of bytes moved by a completed transfer, including a
    /// control request's setup packet.
    fn result(&self) -> io::Result<usize> {
        self.idle()?;
        // SAFETY: not in flight.
        let transfer = unsafe { &*self.raw };
        match transfer.status {
            sys::usb_transfer_status_t_USB_TRANSFER_STATUS_COMPLETED => {
                Ok(usize::try_from(transfer.actual_num_bytes)
                    .unwrap_or(0)
                    .min(transfer.data_buffer_size))
            }
            status => Err(status_error(status)),
        }
    }

    /// Cancels an in-flight bulk transfer and waits for its callback.
    fn cancel(&mut self, device: DeviceHandle, endpoint: u8) {
        if !self.in_flight {
            return;
        }
        // Halting waits until the channel has stopped; flushing then
        // completes the transfer as cancelled.
        let cancelled = esp!(unsafe { sys::usb_host_endpoint_halt(device.0, endpoint) })
            .and_then(|()| esp!(unsafe { sys::usb_host_endpoint_flush(device.0, endpoint) }));
        if let Err(err) = cancelled {
            log::error!("USB: cannot cancel a transfer on endpoint {endpoint:02x}: {err}");
        }
        if !self.wait(CANCEL_TIMEOUT) {
            log::error!("USB: a transfer on endpoint {endpoint:02x} was not cancelled");
        }
    }

    /// Without blocking: whether the transfer is no longer in flight. If it
    /// still is, halts and flushes its endpoint again.
    fn poll_cancel(&mut self, device: DeviceHandle, endpoint: u8) -> bool {
        if self.wait(Duration::ZERO) {
            return true;
        }
        let cancelled = esp!(unsafe { sys::usb_host_endpoint_halt(device.0, endpoint) })
            .and_then(|()| esp!(unsafe { sys::usb_host_endpoint_flush(device.0, endpoint) }));
        if let Err(err) = cancelled {
            log::debug!("USB: cannot cancel a transfer on endpoint {endpoint:02x}: {err}");
        }
        self.wait(Duration::ZERO)
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        if !self.wait(Duration::ZERO) {
            log::error!("USB: leaking a transfer that is still in flight");
            return;
        }
        if let Err(err) = esp!(unsafe { sys::usb_host_transfer_free(self.raw) }) {
            log::error!("USB: cannot free a transfer: {err}");
            return;
        }
        // SAFETY: the transfer is freed, so its callback can no longer run.
        unsafe { ManuallyDrop::drop(&mut self.completion) };
    }
}

/// Called by the library from within `usb_host_client_handle_events`, on the
/// client thread, after the transfer stopped being in flight.
unsafe extern "C" fn transfer_done(transfer: *mut sys::usb_transfer_t) {
    // SAFETY: `context` is the transfer's completion, which is not freed
    // while the transfer is in flight.
    let completion = &*(*transfer).context.cast::<Completion>();
    let mut done = completion
        .done
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *done = true;
    completion.signal.notify_all();
}

fn status_error(status: sys::usb_transfer_status_t) -> io::Error {
    let (kind, message) = match status {
        sys::usb_transfer_status_t_USB_TRANSFER_STATUS_NO_DEVICE => {
            (io::ErrorKind::NotConnected, "USB printer disconnected")
        }
        sys::usb_transfer_status_t_USB_TRANSFER_STATUS_STALL => {
            (io::ErrorKind::BrokenPipe, "USB endpoint stalled")
        }
        sys::usb_transfer_status_t_USB_TRANSFER_STATUS_TIMED_OUT => {
            (io::ErrorKind::TimedOut, "USB transfer timed out")
        }
        sys::usb_transfer_status_t_USB_TRANSFER_STATUS_CANCELED => {
            (io::ErrorKind::ConnectionAborted, "USB transfer cancelled")
        }
        sys::usb_transfer_status_t_USB_TRANSFER_STATUS_OVERFLOW => {
            (io::ErrorKind::InvalidData, "USB transfer overflow")
        }
        _ => (io::ErrorKind::Other, "USB transfer error"),
    };
    io::Error::new(kind, message)
}

fn io_error(err: EspError) -> io::Error {
    let kind = match err.code() {
        sys::ESP_ERR_NO_MEM => io::ErrorKind::OutOfMemory,
        sys::ESP_ERR_TIMEOUT => io::ErrorKind::TimedOut,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, err)
}

/// The time left of an operation's timeout.
struct Deadline {
    start: Instant,
    timeout: Duration,
}

impl Deadline {
    /// A zero timeout has already passed.
    fn new(timeout: Duration) -> io::Result<Self> {
        let deadline = Self {
            start: Instant::now(),
            timeout,
        };
        deadline.remaining()?;
        Ok(deadline)
    }

    fn remaining(&self) -> io::Result<Duration> {
        let remaining = self.timeout.saturating_sub(self.start.elapsed());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(remaining)
    }
}

struct UsbTransport {
    shared: Arc<Shared>,
    connection: Connection,
    device: DeviceHandle,
    interface: PrinterInterface,
    /// Lent by the printer; `None` only while dropping.
    transfers: Option<Transfers>,
    claimed: bool,
    /// Received bytes not yet read, in the IN transfer's buffer.
    unread: Range<usize>,
    write_failed: bool,
    read_failed: bool,
}

impl UsbTransport {
    fn open(shared: &Arc<Shared>, connection: &Connection, timeout: Duration) -> io::Result<Self> {
        let deadline = Deadline::new(timeout)?;
        let Connection::Usb {
            vendor_id,
            product_id,
            serial,
        } = connection
        else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "only usb:// connections are supported",
            ));
        };

        let mut state = shared.lock();
        if state.stopped {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let printer = state
            .printer
            .as_mut()
            .filter(|p| {
                !p.gone
                    && (p.vid, p.pid) == (*vendor_id, *product_id)
                    && serial.as_deref().is_none_or(|s| p.serial_eq(s))
            })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "USB printer not found"))?;
        let transfers = printer.io.lend().map_err(|unavailable| {
            io::Error::new(
                io::ErrorKind::ResourceBusy,
                match unavailable {
                    Unavailable::InUse => "USB printer is in use",
                    Unavailable::Recovering => "USB printer is recovering from a failed transfer",
                },
            )
        })?;
        // From here on, dropping the transport gives the transfers back.
        let mut transport = Self {
            shared: Arc::clone(shared),
            connection: connection.clone(),
            device: printer.device,
            interface: printer.interface,
            transfers: Some(transfers),
            claimed: false,
            unread: 0..0,
            write_failed: false,
            read_failed: false,
        };
        drop(state);

        transport.claim(&deadline)?;
        Ok(transport)
    }

    fn claim(&mut self, deadline: &Deadline) -> io::Result<()> {
        let interface = self.interface;
        esp!(unsafe {
            sys::usb_host_interface_claim(
                self.shared.client.0,
                self.device.0,
                interface.number,
                interface.alternate,
            )
        })
        .map_err(io_error)?;
        self.claimed = true;
        if interface.alternate != 0 {
            self.control(
                usb_request::set_interface(interface.number, interface.alternate),
                deadline,
            )?;
        }
        // Claiming creates the host's endpoints with data toggle DATA0, but
        // the printer's endpoints keep theirs from an earlier transport.
        // Reset them to DATA0 too; otherwise the printer may drop the first
        // packet as a retransmission.
        for endpoint in [Some(interface.bulk_out), interface.bulk_in]
            .into_iter()
            .flatten()
        {
            self.control(usb_request::clear_endpoint_halt(endpoint.address), deadline)?;
        }
        Ok(())
    }

    fn transfers(&mut self) -> &mut Transfers {
        self.transfers
            .as_mut()
            .expect("transfers are only taken when dropping")
    }

    /// Fails once the printer is disconnected or the client stops.
    fn check_connected(&self) -> io::Result<()> {
        let state = self.shared.lock();
        match &state.printer {
            Some(printer) if !state.stopped && !printer.gone => Ok(()),
            _ => Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "USB printer disconnected",
            )),
        }
    }

    /// Sends a control request and returns the data the device sent back.
    fn control(&mut self, setup: [u8; SETUP_LEN], deadline: &Deadline) -> io::Result<&[u8]> {
        self.check_connected()?;
        let (client, device) = (self.shared.client.0, self.device);
        let control = &mut self.transfers().control;
        // An earlier request that timed out may still be in flight.
        if !control.wait(deadline.remaining()?) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let len = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
        control.submit_control(client, device, setup, len)?;
        // A request that times out stays in flight: control transfers
        // cannot be cancelled.
        if !control.wait(deadline.remaining()?) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let received = control.result()?.saturating_sub(SETUP_LEN).min(len);
        Ok(&control.buffer()?[SETUP_LEN..SETUP_LEN + received])
    }

    fn read_unread(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let unread = self.unread.clone();
        let input = self
            .transfers()
            .input
            .as_mut()
            .ok_or(io::ErrorKind::Unsupported)?;
        let len = buffer.len().min(unread.len());
        buffer[..len].copy_from_slice(&input.buffer()?[unread.start..unread.start + len]);
        self.unread.start += len;
        Ok(len)
    }
}

impl Transport for UsbTransport {
    fn usb_port_status(&mut self, timeout: Duration) -> io::Result<u8> {
        let deadline = Deadline::new(timeout)?;
        match self.control(
            usb_request::get_port_status(self.interface.number),
            &deadline,
        )? {
            [status] => Ok(*status),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid GET_PORT_STATUS length",
            )),
        }
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            readable: self.interface.bulk_in.is_some(),
        }
    }

    fn connection(&self) -> Option<&Connection> {
        Some(&self.connection)
    }

    fn write(&mut self, bytes: &[u8], timeout: Duration) -> io::Result<usize> {
        let deadline = Deadline::new(timeout)?;
        if bytes.is_empty() {
            return Ok(0);
        }
        if self.write_failed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "an earlier USB write failed; open a new transport",
            ));
        }
        self.check_connected()?;
        let (device, endpoint) = (self.device, self.interface.bulk_out);
        let out = &mut self.transfers().out;
        let buffer = out.buffer()?;
        let len = bytes.len().min(usb_request::out_transfer_len(
            buffer.len(),
            endpoint.max_packet_size,
        ));
        buffer[..len].copy_from_slice(&bytes[..len]);
        // Nothing is sent if submitting fails.
        out.submit(device, endpoint.address, len)?;
        let result = match deadline.remaining() {
            Ok(remaining) if out.wait(remaining) => out.result(),
            _ => {
                out.cancel(device, endpoint.address);
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "USB write timed out; some data may have been sent",
                ))
            }
        };
        match result {
            Ok(written) => Ok(written.min(len)),
            Err(err) => {
                self.write_failed = true;
                Err(err)
            }
        }
    }

    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let Some(endpoint) = self.interface.bulk_in else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        if buffer.is_empty() {
            return Ok(0);
        }
        if !self.unread.is_empty() {
            return self.read_unread(buffer);
        }
        let deadline = Deadline::new(timeout)?;
        if self.read_failed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "an earlier USB read failed; open a new transport",
            ));
        }
        let device = self.device;
        loop {
            let remaining = deadline.remaining()?;
            self.check_connected()?;
            let Some(input) = self.transfers().input.as_mut() else {
                return Err(io::ErrorKind::Unsupported.into());
            };
            // A read that timed out stays submitted, so that no received
            // data is lost.
            if !input.in_flight {
                let len = usb_request::in_transfer_len(
                    buffer.len(),
                    input.buffer()?.len(),
                    endpoint.max_packet_size,
                )
                .ok_or(io::ErrorKind::InvalidData)?;
                input.submit(device, endpoint.address, len)?;
            }
            if !input.wait(remaining) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match input.result() {
                // A zero-length packet: read again.
                Ok(0) => continue,
                Ok(received) => {
                    self.unread = 0..received;
                    return self.read_unread(buffer);
                }
                Err(err) => {
                    self.read_failed = true;
                    return Err(err);
                }
            }
        }
    }
}

impl Drop for UsbTransport {
    fn drop(&mut self) {
        let Some(mut transfers) = self.transfers.take() else {
            return;
        };
        transfers.cancel();
        // Available again only once no transfer is in flight and the
        // interface is released. Otherwise the client thread retries.
        let recovered = Recovery::new(transfers, self.claimed).step();
        let recovering = recovered.is_err();
        if recovering {
            log::warn!(
                "USB: printer unavailable until its transfers end and its interface is released"
            );
        }
        let mut state = self.shared.lock();
        let wake = recovering || state.stopped;
        match state.printer.as_mut().filter(|p| p.device == self.device) {
            Some(printer) => {
                printer.io.restore(recovered);
                if wake || printer.gone {
                    drop(state);
                    self.shared.wake_client();
                }
            }
            // Not reached: the client keeps a printer while it is lent. Leak
            // rather than free transfers that may be in flight.
            None => mem::forget(recovered),
        }
    }
}
