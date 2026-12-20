//! Commands typed on the serial console (UART0, the board's USB-UART
//! port), handled one at a time on their own thread.

use std::thread::{self, JoinHandle};

use esp_idf_svc::hal::delay::BLOCK;
use esp_idf_svc::sys::{self, esp, EspError};
use prentio_firmware::console::{Command, LineBuffer};

use crate::print_test;
use crate::usb::UsbTransportFactory;

const UART: sys::uart_port_t = sys::CONFIG_ESP_CONSOLE_UART_NUM as _;
/// The UART driver's receive buffer; it must exceed the 128-byte hardware
/// FIFO.
const RX_BUFFER_LEN: usize = 256;
/// Prent prepares and submits on this thread.
const STACK_SIZE: usize = 16 * 1024;

/// Starts reading commands. Log output keeps going to the console as
/// before: only receiving uses the UART driver.
pub fn start(usb: UsbTransportFactory) -> Result<JoinHandle<()>, EspError> {
    esp!(unsafe {
        sys::uart_driver_install(UART, RX_BUFFER_LEN as _, 0, 0, core::ptr::null_mut(), 0)
    })?;
    thread::Builder::new()
        .name("console".into())
        .stack_size(STACK_SIZE)
        .spawn(move || read_commands(&usb))
        .map_err(|err| {
            log::error!("Console: cannot start its thread: {err}");
            EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>()
        })
}

fn read_commands(usb: &UsbTransportFactory) {
    log::info!("Console: type 'help' for commands");
    let mut line = LineBuffer::new();
    let mut received = [0; 32];
    loop {
        let read = unsafe {
            sys::uart_read_bytes(
                UART,
                received.as_mut_ptr().cast(),
                received.len() as _,
                BLOCK,
            )
        };
        let Ok(read) = usize::try_from(read) else {
            log::error!("Console: cannot read the UART");
            return;
        };
        for &byte in &received[..read.min(received.len())] {
            match line.push(byte) {
                None => {}
                Some(Ok(text)) => match Command::parse(text) {
                    Ok(command) => {
                        log::info!("Console: {text}");
                        print_test::run(command, usb);
                    }
                    Err(err) => log::warn!("Console: {err:?}: {text}; type 'help'"),
                },
                Some(Err(err)) => log::warn!("Console: {err:?}"),
            }
        }
    }
}
