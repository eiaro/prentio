use esp_idf_svc::sys;

mod usb;

fn main() {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Prentio firmware {}", env!("CARGO_PKG_VERSION"));

    // Nothing submits print jobs yet: the factory is kept for the job
    // handling to come.
    let (_printers, usb) = match usb::start() {
        Ok(started) => started,
        Err(err) => {
            log::error!("USB host not started: {err}");
            return;
        }
    };
    if usb.join().is_err() {
        log::error!("USB host thread panicked");
    }
}
