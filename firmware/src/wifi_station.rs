//! Wi-Fi station with DHCP, on its own thread: connects, logs the address,
//! and reconnects with backoff when the connection or the address is lost.
//!
//! The SSID and password come from the build environment
//! (`PRENTIO_WIFI_SSID`, `PRENTIO_WIFI_PASSWORD`), never from the
//! repository. Without an SSID, Wi-Fi stays off.

use core::time::Duration;
use std::thread::{self, JoinHandle};

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sys::{self, EspError};
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi};
use prentio_firmware::wifi::{Backoff, Credentials};

const STACK_SIZE: usize = 8 * 1024;
/// How often a connected station checks that it still has its address.
const CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// Starts the station thread. `Ok(None)` if built without an SSID.
pub fn start(
    modem: Modem<'static>,
    event_loop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
) -> Result<Option<JoinHandle<()>>, EspError> {
    let credentials = match Credentials::new(
        option_env!("PRENTIO_WIFI_SSID"),
        option_env!("PRENTIO_WIFI_PASSWORD"),
    ) {
        Ok(Some(credentials)) => credentials,
        Ok(None) => {
            log::info!("Wi-Fi: off, built without PRENTIO_WIFI_SSID");
            return Ok(None);
        }
        Err(err) => {
            log::error!("Wi-Fi: off, invalid build credentials: {err:?}");
            return Ok(None);
        }
    };
    let invalid = |_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_ARG }>();
    let configuration = Configuration::Client(ClientConfiguration {
        ssid: credentials.ssid.try_into().map_err(invalid)?,
        password: credentials.password.try_into().map_err(invalid)?,
        // The weakest accepted: WPA2 also admits WPA3 networks.
        auth_method: if credentials.is_open() {
            AuthMethod::None
        } else {
            AuthMethod::WPA2Personal
        },
        ..Default::default()
    });

    let mut wifi = BlockingWifi::wrap(
        EspWifi::new(modem, event_loop.clone(), Some(nvs))?,
        event_loop,
    )?;
    wifi.set_configuration(&configuration)?;
    wifi.start()?;
    log::info!("Wi-Fi: station started for {:?}", credentials.ssid);

    thread::Builder::new()
        .name("wifi".into())
        .stack_size(STACK_SIZE)
        .spawn(move || run(wifi))
        .map(Some)
        .map_err(|err| {
            log::error!("Wi-Fi: cannot start its thread: {err}");
            EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>()
        })
}

/// Connects, and reconnects whenever the connection or the address is lost.
fn run(mut wifi: BlockingWifi<EspWifi<'static>>) {
    let mut backoff = Backoff::new();
    loop {
        log::info!("Wi-Fi: connecting");
        match connect(&mut wifi) {
            Ok(()) => {
                backoff.reset();
                stay_connected(&wifi);
                log::warn!("Wi-Fi: disconnected");
            }
            Err(err) => {
                let delay = backoff.next_delay();
                log::warn!("Wi-Fi: not connected: {err}; retrying in {delay:?}");
                // Start the next attempt from a clean state.
                if let Err(err) = wifi.disconnect() {
                    log::debug!("Wi-Fi: disconnect: {err}");
                }
                thread::sleep(delay);
            }
        }
    }
}

/// Associates, then waits for a DHCP address. Each step is bounded (15 s).
fn connect(wifi: &mut BlockingWifi<EspWifi<'static>>) -> Result<(), EspError> {
    if !wifi.is_connected()? {
        wifi.connect()?;
    }
    wifi.wait_netif_up()?;
    let info = wifi.wifi().sta_netif().get_ip_info()?;
    log::info!(
        "Wi-Fi: connected, IP {}, subnet {}, DNS {:?}; free heap {} bytes",
        info.ip,
        info.subnet,
        info.dns,
        unsafe { sys::esp_get_free_heap_size() },
    );
    Ok(())
}

/// Returns once the station has lost its connection or its address.
fn stay_connected(wifi: &BlockingWifi<EspWifi<'static>>) {
    loop {
        thread::sleep(CHECK_INTERVAL);
        match wifi.is_up() {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => {
                log::warn!("Wi-Fi: cannot read the station state: {err}");
                return;
            }
        }
    }
}
