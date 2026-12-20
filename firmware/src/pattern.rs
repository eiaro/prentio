//! The test label: a frame along the edges of the printable area, and bars
//! of growing width across it, so that missing dots, offsets and scaling
//! show on paper.

/// Frame width in dots.
const FRAME: u32 = 4;
/// Bar and gap period in dots.
const PERIOD: u32 = 32;

/// Whether the dot at column `x` and row `y` of a `width` × `height` label
/// is black.
pub fn is_black(x: u32, y: u32, width: u32, height: u32) -> bool {
    if x >= width || y >= height {
        return false;
    }
    let frame =
        x < FRAME || y < FRAME || x >= width - FRAME.min(width) || y >= height - FRAME.min(height);
    // Inside the frame, with a gap of one frame width: bars whose width
    // grows from 1 dot by one dot per period.
    let inner = x >= 2 * FRAME && x + 2 * FRAME < width && y >= 2 * FRAME && y + 2 * FRAME < height;
    let offset = x.saturating_sub(2 * FRAME);
    let bar = inner && offset % PERIOD <= (offset / PERIOD) % (PERIOD / 2);
    frame || bar
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(y: u32, width: u32, height: u32) -> String {
        (0..width)
            .map(|x| {
                if is_black(x, y, width, height) {
                    '#'
                } else {
                    '.'
                }
            })
            .collect()
    }

    #[test]
    fn frame() {
        let (width, height) = (696, 32);
        for x in 0..width {
            assert!(is_black(x, 0, width, height));
            assert!(is_black(x, height - 1, width, height));
        }
        for y in 0..height {
            assert!(is_black(0, y, width, height));
            assert!(is_black(width - 1, y, width, height));
            assert!(!is_black(
                FRAME,
                y.clamp(FRAME, height - FRAME - 1),
                width,
                height
            ));
        }
    }

    #[test]
    fn bars_grow() {
        let line = row(16, 120, 32);
        assert_eq!(&line[..8], "####....");
        // The first bar is 1 dot, the next 2, then 3.
        assert_eq!(&line[8..10], "#.");
        assert_eq!(&line[40..43], "##.");
        assert_eq!(&line[72..76], "###.");
        assert_eq!(&line[112..], "....####");
    }

    #[test]
    fn outside_and_tiny_labels() {
        assert!(!is_black(10, 0, 10, 10));
        assert!(!is_black(0, 10, 10, 10));
        assert!(is_black(0, 0, 1, 1));
        assert!(is_black(2, 2, 5, 5));
    }
}
