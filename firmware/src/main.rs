mod usb;

use esp_idf_svc::sys;

fn main() {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Prentio firmware {}", env!("CARGO_PKG_VERSION"));

    if let Err(err) = usb::run() {
        log::error!("USB host stopped: {err}");
    }
}
