use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sys::{self, EspError};

mod print_test;
mod serial_console;
mod usb;
mod wifi_station;

fn main() {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Prentio firmware {}", env!("CARGO_PKG_VERSION"));

    // Wi-Fi is independent of printing: if it fails, the print test still
    // works.
    if let Err(err) = start_wifi() {
        log::error!("Wi-Fi not started: {err}");
    }

    let (printers, usb) = match usb::start() {
        Ok(started) => started,
        Err(err) => {
            log::error!("USB host not started: {err}");
            return;
        }
    };
    // Printing happens only on a console command, never on startup or when
    // a printer is connected.
    if let Err(err) = serial_console::start(printers) {
        log::error!("Console not started: {err}");
    }
    if usb.join().is_err() {
        log::error!("USB host thread panicked");
    }
}

fn start_wifi() -> Result<(), EspError> {
    let peripherals = Peripherals::take()?;
    // The station thread keeps running on its own.
    wifi_station::start(
        peripherals.modem,
        EspSystemEventLoop::take()?,
        EspDefaultNvsPartition::take()?,
    )?;
    Ok(())
}
