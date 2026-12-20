// esp-idf-sys only includes `usb/usb_host.h` for a component named `usb`.
// Since ESP-IDF v6.0 it is the managed component `espressif__usb`, so the
// header is passed to esp-idf-sys here instead.
#include "usb/usb_host.h"
