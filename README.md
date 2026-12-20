# SimDial

A desktop phone for cellular modem boards, written in Rust with [GPUI](https://gpui.rs).
Plug in a modem, and place and receive ordinary phone calls from your Linux desktop.

![Keypad](docs/keypad.png)

| In a call | Incoming call |
|---|---|
| ![Active call](docs/call.png) | ![Incoming call](docs/incoming.png) |

| Advanced settings | AT console |
|---|---|
| ![Advanced settings](docs/advanced.png) | ![Console](docs/console.png) |

## Supported boards

| Board | Network | How it connects | Where the call audio goes |
|---|---|---|---|
| SIMCom **SIM7600G-H** (for example the Waveshare 4G dongle) | LTE, with VoLTE | USB | Through this computer: any speaker and microphone |
| Ai-Thinker **A6** | GSM (2G) | UART, through any USB-UART bridge | The module's own headset jack or audio pins |

Both boards can be connected at the same time. Pick the one to call with in the sidebar.

Status: this is a first release. Connecting, status and settings have been checked
on a real SIM7600G-H; everything else, including calls and call audio from the app,
has so far only been exercised against the built-in simulator. The AT command
sequences and the SIM7600 audio path were worked out on both boards beforehand.
Please open an issue with the console log if something misbehaves.

## Features

- Keypad with keyboard entry, paste, and redial
- Incoming calls with caller ID, answer and decline
- In-call mute, DTMF tones, call timer, and live level meters (SIM7600)
- Call history
- Per-board advanced settings: ports, audio devices, gains, output routing, sample rate
- A raw AT console for each board
- Boards are found automatically by their USB identity and reconnect when replugged
- `--demo` mode with simulated modems, to try the app without hardware

## Build and run

You need a recent stable Rust (GPUI tracks the latest stable; run `rustup update stable`)
and these system libraries:

| Distribution | Packages |
|---|---|
| Arch | `base-devel libpulse libxkbcommon wayland fontconfig vulkan-icd-loader systemd-libs` |
| Debian / Ubuntu | `build-essential pkg-config libpulse-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev libudev-dev libx11-xcb-dev libvulkan1` |
| Fedora | `gcc pkgconf-pkg-config pulseaudio-libs-devel libxkbcommon-devel libxkbcommon-x11-devel wayland-devel fontconfig-devel systemd-devel libxcb-devel vulkan-loader` |

The package lists for Debian and Fedora are a best guess; if the build stops on a
missing library, install its `-dev` / `-devel` package.

```sh
git clone https://github.com/binoyp/simdial
cd simdial
cargo run --release            # with your boards
cargo run --release -- --demo  # with simulated boards
```

Sound goes through PulseAudio or PipeWire (with `pipewire-pulse`). The audio device
lists in Advanced are read with `pactl`; without it only "System default" is offered.

### Command line

```
simdial [--demo] [--view keypad|recents|advanced|console] [--device sim7600|a6]
simdial probe [--demo]     # no window: print what each board reports
```

## Setting up the SIM7600G-H

1. Your user must be able to open serial ports. Add yourself to the group that owns
   `/dev/ttyUSB*` (`uucp` on Arch, `dialout` on Debian and Fedora) and log in again.

2. If ModemManager is running, it holds both of the modem's AT ports and SimDial cannot
   open either. Install the udev rule in this repository, which makes ModemManager leave
   the second AT port alone and adds the stable names `/dev/sim7600-at` and
   `/dev/sim7600-audio`:

   ```sh
   sudo cp udev/70-simdial.rules /etc/udev/rules.d/
   sudo udevadm control --reload
   sudo udevadm trigger
   sudo systemctl restart ModemManager
   ```

   Mobile data through ModemManager keeps working alongside SimDial.

3. Start SimDial. The board should show its operator and signal within a few seconds.

How the audio works: once a call connects, SimDial sends `AT+CPCMREG=1`, and the modem
streams raw 16-bit mono PCM over its USB audio port (interface 4). SimDial copies that
to your speaker and your microphone back to the modem. The sample rate is 8 kHz or
16 kHz depending on the modem's `AT+CPCMFRM` setting; SimDial reads it and matches it.

## Setting up the A6

The A6 has no USB data connection. Its micro-USB socket on most boards is power only,
so it needs a USB-UART bridge with 3.3 V logic.

| Bridge | A6 |
|---|---|
| TX | `U_RXD` |
| RX | `U_TXD` |
| GND | `GND` |

- Use `U_TXD` / `U_RXD`. The `H_TXD` / `H_RXD` pair is the firmware download port and
  does not answer AT commands.
- Power the module from a supply that can deliver 2 A bursts, and start it by holding
  `PWR_KEY` high for about two seconds.
- The module's serial pins are about 2.8 V. Do not connect an RS-232 level adapter.
- Plug a headset into the module's audio jack. Call audio never passes through the computer.

SimDial finds common bridges by USB ID (CP210x, CH340, FT232R, the Raspberry Pi Debug
Probe, and a Waveshare RP2350-GEEK running a CircuitPython bridge). For anything else,
choose the port in **Advanced → Serial port**. The default speed is 115200 baud.

If ModemManager is running it may probe the bridge with its own AT commands. The udev
rules file has a line per bridge to stop that; uncomment the one you use.

## Keyboard

| Keys | Action |
|---|---|
| `0`-`9` `+` `*` `#` | Type a number, or send tones during a call |
| `Enter` | Call, or answer an incoming call |
| `Esc` | Clear the number, end or decline a call |
| `Backspace` | Delete the last digit |
| `Ctrl V` | Paste a number (spaces and dashes are removed) |
| `M` | Mute or unmute during a call |
| `Ctrl 1` to `Ctrl 4` | Keypad, Recents, Advanced, Console |

## Files

| What | Where |
|---|---|
| Settings | `~/.config/simdial/config.toml` |
| Call history | `~/.local/share/simdial/history.json` |

Nothing is written in demo mode.

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| "Port is in use by another program" | ModemManager holds the port. Install the udev rule. |
| "No permission to open ..." | Your user is not in `uucp` / `dialout`. |
| SIM7600 calls connect but there is no sound | Check the Audio port and the Speaker / Microphone choices in Advanced. The console shows whether `AT+CPCMREG=1` was accepted. |
| Voices sound slow, fast or garbled on the SIM7600 | Sample-rate mismatch. Set Sample rate in Advanced to 8 kHz or 16 kHz explicitly. |
| A6 "is not answering" | Module not started (`PWR_KEY`), TX/RX swapped, wrong port or baud rate, or a weak power supply. |
| "No service" | No SIM, no coverage for that network type, or the SIM is not provisioned for it. The A6 needs a 2G network. |

The **Console** view shows the AT traffic for the selected board and accepts raw commands,
which is the quickest way to see what the modem itself says.

## Limitations

- Linux only for now.
- Voice calls only: no SMS, USSD, or contacts yet.
- One call at a time per board; call waiting and hold are not handled.
- Other SIM7600 variants should work if they use the same USB ID (`1e0e:9001`) and port
  layout, but only the G-H has been used.

## How it is built

- `src/modem/` — one worker thread per board that owns the serial link and speaks AT.
  `driver.rs` is the state machine, `simulator.rs` the pretend modem behind `--demo`.
- `src/audio.rs` — the PCM bridge between the SIM7600's audio port and PulseAudio.
- `src/ui/` — the GPUI interface, one file per screen.

## Credits and licence

SimDial is released under the MIT licence; see [LICENSE](LICENSE).

- [GPUI](https://github.com/zed-industries/gpui) by Zed Industries, Apache-2.0
- Icons from [Feather](https://feathericons.com), MIT
