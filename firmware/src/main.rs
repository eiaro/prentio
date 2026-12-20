use esp_idf_svc::sys;

mod print_test;
mod serial_console;
mod usb;

fn main() {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Prentio firmware {}", env!("CARGO_PKG_VERSION"));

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
