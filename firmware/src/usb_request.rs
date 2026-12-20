//! USB control requests (USB 2.0, section 9.4, and USB Printer Class 1.1,
//! section 4.2), string descriptors and bulk transfer sizes. No allocation.

/// The length of a control request's setup packet.
pub const SETUP_LEN: usize = 8;

const CLEAR_FEATURE: u8 = 0x01;
const SET_INTERFACE: u8 = 0x0b;
const ENDPOINT_HALT: u16 = 0x00;
const GET_PORT_STATUS: u8 = 0x01;

/// The most packets the ESP-IDF USB host can move in one transfer
/// (`usb_host_transfer_alloc` documentation, `espressif/usb` 1.7.0).
const MAX_PACKETS_PER_TRANSFER: usize = 127;

const STRING_DESCRIPTOR: u8 = 0x03;

fn setup(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> [u8; SETUP_LEN] {
    let [v0, v1] = value.to_le_bytes();
    let [i0, i1] = index.to_le_bytes();
    let [l0, l1] = length.to_le_bytes();
    [request_type, request, v0, v1, i0, i1, l0, l1]
}

/// CLEAR_FEATURE(ENDPOINT_HALT): clears a halt and resets the device's data
/// toggle of the endpoint to DATA0.
pub fn clear_endpoint_halt(endpoint: u8) -> [u8; SETUP_LEN] {
    // Host to device, standard, endpoint.
    setup(0x02, CLEAR_FEATURE, ENDPOINT_HALT, endpoint.into(), 0)
}

/// SET_INTERFACE: selects an alternate setting.
pub fn set_interface(interface: u8, alternate: u8) -> [u8; SETUP_LEN] {
    // Host to device, standard, interface.
    setup(0x01, SET_INTERFACE, alternate.into(), interface.into(), 0)
}

/// GET_PORT_STATUS of a printer interface. The device answers with one byte.
pub fn get_port_status(interface: u8) -> [u8; SETUP_LEN] {
    // Device to host, class, interface.
    setup(0xa1, GET_PORT_STATUS, 0, interface.into(), 1)
}

/// The largest OUT transfer for a buffer of `buffer_len` bytes and an
/// endpoint of `max_packet_size` bytes.
pub fn out_transfer_len(buffer_len: usize, max_packet_size: u16) -> usize {
    buffer_len.min(MAX_PACKETS_PER_TRANSFER * usize::from(max_packet_size))
}

/// The length of an IN transfer to read up to `wanted` bytes into a buffer
/// of `buffer_len` bytes: whole packets, at least one, as the ESP-IDF USB
/// host requires. `None` if the buffer cannot hold one packet.
pub fn in_transfer_len(wanted: usize, buffer_len: usize, max_packet_size: u16) -> Option<usize> {
    let packet = usize::from(max_packet_size);
    if packet == 0 {
        return None;
    }
    let limit = out_transfer_len(buffer_len, max_packet_size) / packet * packet;
    let len = wanted.max(1).div_ceil(packet) * packet;
    (limit > 0).then(|| len.min(limit))
}

/// The characters of a string descriptor (UTF-16LE), replacing invalid
/// UTF-16 with U+FFFD. A malformed descriptor has no characters.
pub fn string_chars(descriptor: &[u8]) -> impl Iterator<Item = char> + '_ {
    let text = match descriptor {
        [len, STRING_DESCRIPTOR, ..] if usize::from(*len) <= descriptor.len() => {
            &descriptor[2..usize::from(*len)]
        }
        _ => &[],
    };
    char::decode_utf16(
        text.as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes),
    )
    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}

/// Whether a string descriptor holds exactly `expected`.
pub fn string_eq(descriptor: &[u8], expected: &str) -> bool {
    string_chars(descriptor).eq(expected.chars())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_packets() {
        assert_eq!(get_port_status(1), [0xa1, 0x01, 0, 0, 1, 0, 1, 0]);
        assert_eq!(clear_endpoint_halt(0x82), [0x02, 0x01, 0, 0, 0x82, 0, 0, 0]);
        assert_eq!(set_interface(2, 1), [0x01, 0x0b, 1, 0, 2, 0, 0, 0]);
    }

    #[test]
    fn out_transfers_fit_the_host_limit() {
        assert_eq!(out_transfer_len(4096, 512), 4096);
        assert_eq!(out_transfer_len(65536, 64), 127 * 64);
        assert_eq!(out_transfer_len(4096, 8), 127 * 8);
    }

    #[test]
    fn in_transfers_are_whole_packets() {
        assert_eq!(in_transfer_len(32, 512, 64), Some(64));
        assert_eq!(in_transfer_len(65, 512, 64), Some(128));
        assert_eq!(in_transfer_len(0, 512, 64), Some(64));
        assert_eq!(in_transfer_len(10_000, 512, 64), Some(512));
        assert_eq!(in_transfer_len(1, 512, 512), Some(512));
        assert_eq!(in_transfer_len(1000, 500, 64), Some(448), "rounded down");
        assert_eq!(in_transfer_len(1, 256, 512), None);
        assert_eq!(in_transfer_len(1, 512, 0), None);
    }

    fn descriptor(text: &str) -> Vec<u8> {
        let mut out = vec![0, STRING_DESCRIPTOR];
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out[0] = out.len() as u8;
        out
    }

    #[test]
    fn string_descriptors() {
        let serial = descriptor("A1B2-ø");
        assert!(string_eq(&serial, "A1B2-ø"));
        assert!(!string_eq(&serial, "A1B2"));
        assert!(!string_eq(&serial, "A1B2-øx"));
        assert!(string_eq(&descriptor(""), ""));
        assert_eq!(
            string_chars(&descriptor("🖨")).collect::<String>(),
            "🖨",
            "surrogate pairs"
        );
    }

    #[test]
    fn malformed_string_descriptors() {
        let mut long = descriptor("AB");
        long[0] += 2;
        assert!(string_eq(&long, ""), "bLength past the end");
        let mut odd = descriptor("AB");
        odd[0] -= 1;
        assert!(string_eq(&odd, "A"), "trailing half code unit");
        let mut wrong_type = descriptor("AB");
        wrong_type[1] = 0x02;
        assert!(string_eq(&wrong_type, ""));
        assert!(string_eq(&[], ""));
        // A lone surrogate.
        assert!(string_eq(&[4, STRING_DESCRIPTOR, 0x00, 0xd8], "\u{fffd}"));
    }
}
