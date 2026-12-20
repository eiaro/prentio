//! The manual print test: identifies the attached printer, reads its status,
//! and prepares and submits a test label, all through Prent's public API
//! and [`UsbTransportFactory`]. It runs only when a console command asks for
//! it.

use std::error::Error;
use std::sync::Arc;

use prent::discovery::{DeviceCandidate, DiscoveryEvidence};
use prent::drivers::brother_ql::BrotherQlRasterDriver;
use prent::{DriverRegistry, Image, MediaSpec, PrintOptions, Printer};
use prentio_firmware::console::Command;
use prentio_firmware::pattern;

use crate::usb::UsbTransportFactory;

/// Rows of the test label. The driver adds blank rows up to the media's
/// minimum length. 32 rows of 3-byte pixels keep the image under 70 KB.
const LABEL_ROWS: u32 = 32;

type Result<T> = core::result::Result<T, Box<dyn Error>>;

pub fn run(command: Command<'_>, usb: &UsbTransportFactory) {
    let result = match command {
        Command::Help => {
            log::info!("Commands: status | print <media> (for example: print 62)");
            Ok(())
        }
        Command::Status => status(usb),
        Command::Print { media } => print(usb, media),
    };
    if let Err(err) = result {
        log::error!("Print test: {err}");
    }
}

fn registry() -> Result<Arc<DriverRegistry>> {
    let mut registry = DriverRegistry::new();
    registry.register(Arc::new(BrotherQlRasterDriver))?;
    Ok(Arc::new(registry))
}

/// Identifies the attached printer with the registered drivers and
/// configures it for `media`. Without `media`, uses the model's first
/// compatible media: status does not depend on it.
fn printer(usb: &UsbTransportFactory, media: Option<&str>) -> Result<Printer> {
    let attached = usb.attached().ok_or("no USB printer attached")?;
    let candidate = DeviceCandidate {
        connection: attached.connection.clone(),
        evidence: vec![DiscoveryEvidence::UsbDescriptor {
            manufacturer: attached.manufacturer.clone(),
            product: attached.product.clone(),
        }],
    };
    let registry = registry()?;
    let (driver, model) = {
        let mut identified = registry
            .drivers()
            .filter_map(|driver| Some((driver.id(), driver.identify(&candidate)?)));
        let (driver, model) = identified
            .next()
            .ok_or("the attached printer is not identified by any driver")?;
        if identified.next().is_some() {
            return Err("the attached printer is identified by more than one driver".into());
        }
        (driver.to_owned(), model.to_owned())
    };
    log::info!(
        "Print test: {} ({} {}): driver {driver}, model {model}",
        attached.connection.uri().as_deref().unwrap_or("usb"),
        attached.manufacturer.as_deref().unwrap_or("?"),
        attached.product.as_deref().unwrap_or("?"),
    );

    let media = match media {
        Some(media) => MediaSpec::from(media),
        None => {
            registry
                .compatible_media(Some(&driver), &model)?
                .into_iter()
                .next()
                .ok_or("the model has no media")?
                .spec
        }
    };
    Ok(Printer::builder()
        .registry(registry)
        .driver(driver)
        .model(model)
        .media(media)
        .endpoint(attached.connection)
        .transport_factory(Arc::new(usb.clone()))
        .build()?)
}

fn status(usb: &UsbTransportFactory) -> Result<()> {
    let status = printer(usb, None)?.status()?;
    log::info!("Print test: status {status:?}");
    Ok(())
}

fn print(usb: &UsbTransportFactory, media: &str) -> Result<()> {
    let printer = printer(usb, Some(media))?;
    match printer.status() {
        Ok(status) => log::info!("Print test: status {status:?}"),
        // The driver checks readiness again before sending anything.
        Err(err) => log::warn!("Print test: no status: {err}"),
    }

    let resolution = printer
        .capabilities()
        .resolutions
        .first()
        .cloned()
        .ok_or("the model has no resolution")?;
    let width = BrotherQlRasterDriver
        .media_geometry(&printer.model().id, &printer.media().spec, resolution)?
        .width_dots
        .into();
    let pixels = (0..LABEL_ROWS)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let level = if pattern::is_black(x, y, width, LABEL_ROWS) {
                0
            } else {
                255
            };
            [level; 3]
        })
        .collect();
    let image = Image::from_rgb8(width, LABEL_ROWS, pixels)?;
    let job = printer.prepare(&image, &PrintOptions::default())?;
    drop(image);
    log::info!(
        "Print test: {width} × {LABEL_ROWS} dot label on {media}, {} bytes; submitting",
        job.payload().len()
    );

    // Submitted once. Prent never resubmits, and neither does this.
    let result = printer.submit(&job)?;
    match &result.detail {
        Some(detail) => log::warn!("Print test: {:?}: {detail}", result.outcome),
        None => log::info!("Print test: {:?}", result.outcome),
    }
    Ok(())
}
