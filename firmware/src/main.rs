use esp_idf_svc::sys;

// Fails to compile if the USB Host Library bindings are missing.
const _: unsafe extern "C" fn(*const sys::usb_host_config_t) -> sys::esp_err_t =
    sys::usb_host_install;

fn main() {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Prentio firmware {}", env!("CARGO_PKG_VERSION"));
}
