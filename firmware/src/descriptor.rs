//! Parsing of a USB configuration descriptor (USB 2.0, section 9.6.3) into
//! its interfaces, and selection of a printer class interface (USB Printer
//! Class 1.1). No allocation: the descriptor is walked in place.

const INTERFACE: u8 = 0x04;
const ENDPOINT: u8 = 0x05;
const INTERFACE_LEN: usize = 9;
const ENDPOINT_LEN: usize = 7;
const TRANSFER_TYPE_BULK: u8 = 0x02;
const DIRECTION_IN: u8 = 0x80;

pub const CLASS_PRINTER: u8 = 0x07;
pub const SUBCLASS_PRINTER: u8 = 0x01;
/// Raw printer data, host to printer only.
pub const PROTOCOL_UNIDIRECTIONAL: u8 = 0x01;
/// Raw printer data, with data read back on bulk IN.
pub const PROTOCOL_BIDIRECTIONAL: u8 = 0x02;

/// The descriptor is malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A descriptor's `bLength` is shorter than its type requires, or zero.
    BadLength { offset: usize },
    /// A descriptor extends past the end of the configuration.
    Truncated { offset: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    pub address: u8,
    pub max_packet_size: u16,
}

/// One alternate setting of an interface, with its first bulk endpoint in
/// each direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub alternate: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub num_endpoints: u8,
    pub bulk_in: Option<Endpoint>,
    pub bulk_out: Option<Endpoint>,
}

impl Interface {
    /// A raw printer interface the host can send data to. The other printer
    /// class protocols (IEEE 1284.4, IPP over USB) carry framed traffic, not
    /// raw printer data.
    pub fn is_printer(&self) -> bool {
        self.class == CLASS_PRINTER
            && self.subclass == SUBCLASS_PRINTER
            && matches!(
                self.protocol,
                PROTOCOL_UNIDIRECTIONAL | PROTOCOL_BIDIRECTIONAL
            )
            && self.bulk_out.is_some()
    }
}

/// The interfaces of a full configuration descriptor (`wTotalLength` bytes),
/// in order. Stops after the first error.
pub fn interfaces(config: &[u8]) -> Interfaces<'_> {
    Interfaces {
        data: config,
        offset: 0,
    }
}

/// The printer interface to use: the first bidirectional one (it has a bulk
/// IN endpoint for status), else the first unidirectional one.
pub fn printer_interface(config: &[u8]) -> Result<Option<Interface>, Error> {
    let mut unidirectional = None;
    for interface in interfaces(config) {
        let interface = interface?;
        if !interface.is_printer() {
            continue;
        }
        if interface.bulk_in.is_some() {
            return Ok(Some(interface));
        }
        unidirectional = unidirectional.or(Some(interface));
    }
    Ok(unidirectional)
}

pub struct Interfaces<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Interfaces<'a> {
    /// The descriptor at `offset`, checked to fit in the configuration.
    fn descriptor(&self, offset: usize) -> Result<&'a [u8], Error> {
        let len = *self.data.get(offset).ok_or(Error::Truncated { offset })? as usize;
        if len < 2 {
            return Err(Error::BadLength { offset });
        }
        self.data
            .get(offset..offset + len)
            .ok_or(Error::Truncated { offset })
    }

    fn next_interface(&mut self) -> Result<Option<Interface>, Error> {
        // Find the next interface descriptor.
        let desc = loop {
            if self.offset >= self.data.len() {
                return Ok(None);
            }
            let desc = self.descriptor(self.offset)?;
            self.offset += desc.len();
            if desc[1] == INTERFACE {
                break desc;
            }
        };
        if desc.len() < INTERFACE_LEN {
            return Err(Error::BadLength {
                offset: self.offset - desc.len(),
            });
        }
        let mut interface = Interface {
            number: desc[2],
            alternate: desc[3],
            num_endpoints: desc[4],
            class: desc[5],
            subclass: desc[6],
            protocol: desc[7],
            bulk_in: None,
            bulk_out: None,
        };

        // Its endpoints follow, mixed with class-specific descriptors, up to
        // the next interface descriptor.
        while self.offset < self.data.len() {
            let desc = self.descriptor(self.offset)?;
            match desc[1] {
                INTERFACE => break,
                ENDPOINT if desc.len() < ENDPOINT_LEN => {
                    return Err(Error::BadLength {
                        offset: self.offset,
                    })
                }
                ENDPOINT if desc[3] & 0x03 == TRANSFER_TYPE_BULK => {
                    let endpoint = Endpoint {
                        address: desc[2],
                        // Bits 10..0; the high-bandwidth bits apply only to
                        // interrupt and isochronous endpoints.
                        max_packet_size: u16::from_le_bytes([desc[4], desc[5]]) & 0x07ff,
                    };
                    let slot = if endpoint.address & DIRECTION_IN != 0 {
                        &mut interface.bulk_in
                    } else {
                        &mut interface.bulk_out
                    };
                    slot.get_or_insert(endpoint);
                }
                _ => {}
            }
            self.offset += desc.len();
        }
        Ok(Some(interface))
    }
}

impl Iterator for Interfaces<'_> {
    type Item = Result<Interface, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.next_interface().transpose();
        if matches!(item, Some(Err(_))) {
            self.offset = self.data.len();
        }
        item
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(body: &[&[u8]]) -> Vec<u8> {
        let total: usize = 9 + body.iter().map(|d| d.len()).sum::<usize>();
        let num_interfaces = body
            .iter()
            .filter(|d| d[1] == INTERFACE && d[3] == 0)
            .count();
        let mut out = vec![
            9,
            0x02,
            total as u8,
            (total >> 8) as u8,
            num_interfaces as u8,
            1,
            0,
            0x80,
            50,
        ];
        for d in body {
            out.extend_from_slice(d);
        }
        out
    }

    fn interface(number: u8, alternate: u8, endpoints: u8, class: [u8; 3]) -> [u8; 9] {
        [
            9, INTERFACE, number, alternate, endpoints, class[0], class[1], class[2], 0,
        ]
    }

    fn endpoint(address: u8, attributes: u8, max_packet_size: u16) -> [u8; 7] {
        let [lo, hi] = max_packet_size.to_le_bytes();
        [7, ENDPOINT, address, attributes, lo, hi, 0]
    }

    const PRINTER_BIDIRECTIONAL: [u8; 3] = [CLASS_PRINTER, SUBCLASS_PRINTER, 0x02];
    const PRINTER_UNIDIRECTIONAL: [u8; 3] = [CLASS_PRINTER, SUBCLASS_PRINTER, 0x01];
    const PRINTER_1284_4: [u8; 3] = [CLASS_PRINTER, SUBCLASS_PRINTER, 0x03];
    const PRINTER_IPP_USB: [u8; 3] = [CLASS_PRINTER, SUBCLASS_PRINTER, 0x04];

    #[test]
    fn bidirectional_printer() {
        let cfg = config(&[
            &interface(0, 0, 2, PRINTER_BIDIRECTIONAL),
            &endpoint(0x81, 0x02, 64),
            &endpoint(0x02, 0x02, 64),
        ]);
        let printer = printer_interface(&cfg).unwrap().unwrap();
        assert_eq!(printer.number, 0);
        assert_eq!(printer.protocol, 0x02);
        assert_eq!(
            printer.bulk_in,
            Some(Endpoint {
                address: 0x81,
                max_packet_size: 64
            })
        );
        assert_eq!(
            printer.bulk_out,
            Some(Endpoint {
                address: 0x02,
                max_packet_size: 64
            })
        );
    }

    #[test]
    fn prefers_bidirectional_alternate_setting() {
        let cfg = config(&[
            &interface(0, 0, 1, PRINTER_UNIDIRECTIONAL),
            &endpoint(0x01, 0x02, 512),
            &interface(0, 1, 2, PRINTER_BIDIRECTIONAL),
            &endpoint(0x01, 0x02, 512),
            &endpoint(0x82, 0x02, 512),
        ]);
        let printer = printer_interface(&cfg).unwrap().unwrap();
        assert_eq!((printer.number, printer.alternate), (0, 1));
        assert_eq!(printer.bulk_in.unwrap().address, 0x82);
    }

    #[test]
    fn unidirectional_printer_when_no_bidirectional() {
        let cfg = config(&[
            &interface(0, 0, 1, PRINTER_UNIDIRECTIONAL),
            &endpoint(0x01, 0x02, 64),
        ]);
        let printer = printer_interface(&cfg).unwrap().unwrap();
        assert_eq!(printer.bulk_in, None);
        assert_eq!(printer.bulk_out.unwrap().address, 0x01);
    }

    #[test]
    fn printer_interface_of_composite_device() {
        let cfg = config(&[
            &interface(0, 0, 1, [0xff, 0x00, 0x00]),
            &endpoint(0x81, 0x03, 8),
            &interface(1, 0, 2, PRINTER_BIDIRECTIONAL),
            // A class-specific descriptor between interface and endpoints.
            &[4, 0x24, 0x00, 0x00],
            &endpoint(0x02, 0x02, 64),
            &endpoint(0x83, 0x02, 64),
        ]);
        let all: Vec<_> = interfaces(&cfg).collect::<Result<_, _>>().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].bulk_in, None, "interrupt endpoints are not bulk");
        let printer = printer_interface(&cfg).unwrap().unwrap();
        assert_eq!(printer.number, 1);
        assert_eq!(printer.bulk_out.unwrap().address, 0x02);
        assert_eq!(printer.bulk_in.unwrap().address, 0x83);
    }

    #[test]
    fn no_printer_interface() {
        let hid = config(&[
            &interface(0, 0, 1, [0x03, 0x01, 0x01]),
            &endpoint(0x81, 0x03, 8),
        ]);
        assert_eq!(printer_interface(&hid), Ok(None));

        let no_bulk_out = config(&[
            &interface(0, 0, 1, PRINTER_BIDIRECTIONAL),
            &endpoint(0x81, 0x02, 64),
        ]);
        assert_eq!(printer_interface(&no_bulk_out), Ok(None));

        assert_eq!(printer_interface(&config(&[])), Ok(None));
    }

    #[test]
    fn ignores_non_raw_printer_protocols() {
        let framed_only = config(&[
            &interface(0, 0, 2, PRINTER_IPP_USB),
            &endpoint(0x01, 0x02, 512),
            &endpoint(0x82, 0x02, 512),
            &interface(1, 0, 2, PRINTER_1284_4),
            &endpoint(0x03, 0x02, 512),
            &endpoint(0x84, 0x02, 512),
        ]);
        assert_eq!(printer_interface(&framed_only), Ok(None));

        // IPP over USB has bulk IN, but must not win over raw printing.
        let both = config(&[
            &interface(0, 0, 2, PRINTER_IPP_USB),
            &endpoint(0x01, 0x02, 512),
            &endpoint(0x82, 0x02, 512),
            &interface(1, 0, 1, PRINTER_UNIDIRECTIONAL),
            &endpoint(0x03, 0x02, 512),
        ]);
        let printer = printer_interface(&both).unwrap().unwrap();
        assert_eq!((printer.number, printer.protocol), (1, 0x01));
    }

    #[test]
    fn masks_high_bandwidth_bits() {
        let cfg = config(&[
            &interface(0, 0, 1, PRINTER_UNIDIRECTIONAL),
            &endpoint(0x01, 0x02, 0x1200),
        ]);
        let printer = printer_interface(&cfg).unwrap().unwrap();
        assert_eq!(printer.bulk_out.unwrap().max_packet_size, 0x200);
    }

    #[test]
    fn malformed() {
        let mut truncated = config(&[
            &interface(0, 0, 1, PRINTER_BIDIRECTIONAL),
            &endpoint(0x01, 0x02, 64),
        ]);
        truncated.pop();
        assert_eq!(
            printer_interface(&truncated),
            Err(Error::Truncated { offset: 18 })
        );

        let mut zero_length = config(&[&interface(0, 0, 0, PRINTER_BIDIRECTIONAL)]);
        zero_length.push(0);
        assert_eq!(
            printer_interface(&zero_length),
            Err(Error::BadLength { offset: 18 })
        );

        let short_interface = config(&[&[4, INTERFACE, 0, 0]]);
        assert_eq!(
            printer_interface(&short_interface),
            Err(Error::BadLength { offset: 9 })
        );

        let short_endpoint = config(&[
            &interface(0, 0, 1, PRINTER_BIDIRECTIONAL),
            &[4, ENDPOINT, 0x01, 0x02],
        ]);
        assert_eq!(
            printer_interface(&short_endpoint),
            Err(Error::BadLength { offset: 18 })
        );
    }

    #[test]
    fn iteration_stops_after_error() {
        let mut cfg = config(&[&interface(0, 0, 0, PRINTER_BIDIRECTIONAL)]);
        cfg.extend_from_slice(&[1]);
        let mut it = interfaces(&cfg);
        assert!(matches!(
            it.next(),
            Some(Err(Error::BadLength { offset: 18 }))
        ));
        assert_eq!(it.next(), None);
    }
}
