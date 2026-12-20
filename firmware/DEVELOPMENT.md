# Firmware development

How to build the Prentio firmware for the ESP32-S31-Function-CoreBoard-1.
Verified on Windows 11 and on Debian 13 (WSL2), from a clean clone, up to a
linked firmware image. Flashing and running on hardware have not been
verified, because no board is available yet.

## Pinned versions

| What | Version | Pinned in |
| --- | --- | --- |
| Rust | `nightly-2026-10-19` (`rust-src`, `rustfmt`, `clippy`) | `rust-toolchain.toml` |
| ESP-IDF | v6.1.1 | `.cargo/config.toml` |
| Target, MCU | `riscv32imafc-esp-espidf`, `esp32s31` | `.cargo/config.toml` |
| esp-idf-svc, -hal, -sys | 0.54.2, 0.48.0, 0.39.0 | `Cargo.toml`, `Cargo.lock` |
| `espressif/usb` | 1.7.0 | `Cargo.toml`, `components_esp32s31.lock` |
| `libc` | 0.2.191 (0.2.192 fails the esp-idf-sys libc checks) | `Cargo.lock` |
| ldproxy, espflash | 0.3.5, 4.7.0 | installed with `cargo install` |

Newer Rust nightlies cannot build `std` for ESP-IDF yet. Upgrade the
nightly, ESP-IDF and the esp-rs crates together.

## Prerequisites

Required on all hosts:

- `rustup` and `git`.
- Python ≥ 3.10 on `PATH` as `python` or `python3`, with `venv`.
- The ldproxy linker wrapper and espflash:

  ```sh
  cargo install ldproxy --version 0.3.5 --locked
  cargo install espflash --version 4.7.0 --locked
  ```

`rust-toolchain.toml` installs the pinned nightly automatically.

The first build downloads ESP-IDF, its toolchains and a Python environment
into `~/.espressif`. That takes about 8 GB and some minutes.

**libclang:** the ESP-IDF v6.1.1 clang toolchain ships without libclang.
As a result, the first build fails in bindgen with
`Unable to find libclang`. Once that build has installed ESP-IDF, install
`esp-clang-libs` and set `LIBCLANG_PATH` (see your host below). Then build
again.

### Linux

Debian/Ubuntu: `sudo apt install git python3 python3-venv`. For WSL2,
clone into the Linux filesystem, not `/mnt/c`.

```sh
export IDF_PATH=~/.espressif/esp-idf/v6.1.1
~/.espressif/python_env/idf6.1_py3.*_env/bin/python \
    $IDF_PATH/tools/idf_tools.py install esp-clang-libs
export LIBCLANG_PATH=~/.espressif/tools/esp-clang-libs/esp-21.1.3_20260408/esp-clang/lib
```

### Windows

Use PowerShell. Git Bash/MSYS works for `cargo`, but ESP-IDF's
`idf_tools.py` refuses to run there.

- **Python:** if Python is not installed, `uv python install 3.12` gives
  one without admin rights. Add its directory to `PATH` (shown by
  `uv python find 3.12`).
- **Short build directory:** esp-idf-sys rejects build output paths over
  88 characters. Set `$env:CARGO_TARGET_DIR = "C:\t"`, or any short path.
  `.cargo/config.toml` sets `CARGO_WORKSPACE_DIR` so that this still
  works.
- **libclang:**

  ```powershell
  $env:IDF_PATH = "$env:USERPROFILE\.espressif\esp-idf\v6.1.1"
  & "$env:USERPROFILE\.espressif\python_env\idf6.1_py3.12_env\Scripts\python.exe" `
      "$env:IDF_PATH\tools\idf_tools.py" install esp-clang-libs
  $env:LIBCLANG_PATH = "$env:USERPROFILE\.espressif\tools\esp-clang-libs\esp-21.1.3_20260408\esp-clang\bin"
  $env:PATH = "$env:LIBCLANG_PATH;$env:PATH"
  ```

  The `bin` directory must be on `PATH`, because `libclang.dll` depends on
  the other DLLs in it. The Python environment's name depends on your
  Python version.

## Build and check

```sh
cd firmware
cargo build            # or: cargo build --release
cargo fmt --check
cargo clippy -- -D warnings
```

The ESP-IDF target has no test harness. Code that does not depend on
ESP-IDF is in the `lib` target and is tested on the host:

```sh
cargo test --lib --target "$(rustc -vV | sed -n 's/host: //p')"
```

On Windows the host target is usually `x86_64-pc-windows-msvc`. The
`build-std` setting also applies to the host target, so the first run
builds the standard library.

The build writes `prentio` (the ELF) and `bootloader.bin` to
`<target dir>/riscv32imafc-esp-espidf/<profile>/`. It also writes
`partition-table.bin`, but that is ESP-IDF's single-app default: do not
flash it. The partition table is `partitions.csv`, passed to espflash.

esp-idf-sys does not rebuild when `[package.metadata.esp-idf-sys]` in
`Cargo.toml` changes. Run `cargo clean -p esp-idf-sys` after editing it.

## USB Host bindings

The USB Host Library is the managed component `espressif/usb`.
esp-idf-sys only generates bindings for it from a component named `usb`,
so `usb_host_bindings.h` passes the header explicitly
([esp-rs/esp-idf#671](https://github.com/esp-rs/esp-idf/issues/671)). The `usb_host_*`
functions are available as `esp_idf_svc::sys::usb_host_*` and are used in
`src/usb.rs`, so the build fails if they are missing.

## Flash and monitor

Not yet verified on hardware. Flashing or powering a board requires
maintainer authorization (see [AGENTS.md](../AGENTS.md)).

Connect the board's USB-UART port (CP2102N). On Windows, install the
Silicon Labs CP210x driver. On Linux, add your user to the `dialout`
group. Then run, from the build output directory, with `FW` set to this
`firmware` directory:

```sh
espflash flash --monitor --chip esp32s31 --flash-size 16mb \
  --bootloader bootloader.bin --partition-table "$FW/partitions.csv" \
  --partition-table-offset 0x10000 --target-app-partition ota_0 prentio
```

Pass ESP-IDF's own bootloader as shown. espflash's built-in ESP32-S31
bootloader is built for esp-hal images.

To create a flashable image without a board:

```sh
espflash save-image --chip esp32s31 --flash-size 16mb --merge \
  --bootloader bootloader.bin --partition-table "$FW/partitions.csv" \
  --partition-table-offset 0x10000 --target-app-partition ota_0 \
  prentio prentio-merged.bin
```

`sdkconfig.defaults` sets the board's 16 MB flash. ESP-IDF's 2 MB default
selects 32 KB MMU pages, which espflash 4.7.0 rejects for the ESP32-S31.

`partitions.csv` has two 4 MB app slots for OTA (`ota_0`, `ota_1`), with
the table at 0x10000 (see
[issue #11](https://github.com/eiaro/prentio/issues/11)). The bootloader and the app read the table
at the offset set in `sdkconfig.defaults`
(`CONFIG_PARTITION_TABLE_OFFSET`), so `--partition-table-offset` must
match it, or the board does not boot.

The serial console takes commands: `help`, `status`, and `print <media>`.

## Prent

Prent is pinned to a commit in `Cargo.toml`, with `default-features = false`:
its mDNS discovery does not build for ESP-IDF
([eiaro/prent#69](https://github.com/eiaro/prent/issues/69)). Prentio
provides its own USB transport. To work against a local checkout, add an
uncommitted `[patch]` override:

```toml
[patch."https://github.com/eiaro/prent"]
prent = { path = "../../prent/crates/prent" }
```

## Secrets

Do not commit Wi-Fi credentials or local settings. The firmware reads
the Wi-Fi network from the build environment; without
`PRENTIO_WIFI_SSID`, Wi-Fi stays off:

```sh
export PRENTIO_WIFI_SSID='network'
export PRENTIO_WIFI_PASSWORD='passphrase'   # omit for an open network
cargo build
```

Cargo rebuilds when they change. The credentials are embedded in the
built ELF and in flash images: do not share those. Do not put the
variables in `.cargo/config.toml`.
