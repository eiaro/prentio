//! The parts of the firmware that do not depend on ESP-IDF, so they can be
//! tested on the host (see DEVELOPMENT.md).
#![cfg_attr(not(test), no_std)]

pub mod console;
pub mod descriptor;
pub mod pattern;
pub mod recovery;
pub mod usb_request;
pub mod wifi;
