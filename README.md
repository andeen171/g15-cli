# g15

Keyboard backlight, fan, and power-mode control for the Dell G15 5520 on Linux
(likely works on other AW-ELC G-series models — 5511/5515/5525 — untested).
Reverse-engineered from Alienware Command Center's USB traffic — see
[protocol.md](protocol.md) for the full AW-ELC (187c:0550) protocol writeup.

## Why another tool

Existing tools (dell-g-series-controller, OpenRGB) didn't work on this firmware.
Four reasons, all documented in protocol.md:

1. The firmware only answers on the USB **control pipe** — hidraw `write()`
   (what everyone uses) goes to dead interrupt endpoints.
2. The color zones are `0x10-0x13`, not `0-3`.
3. The `0x26` command is *dimming*, inverted: `0` = full brightness, `100` = off.
4. Writes to `/sys/class/leds/dell::kbd_backlight` (Dell SMBIOS) **hard-wedge
   the LED controller** until you cut all power (30 s power button with AC and
   battery removed). See [Protecting the controller](#protecting-the-controller).

## Install

### AUR

```sh
yay -S g15-cli
```

### From source

```sh
cargo install --path .
sudo install -Dm644 99-g15-led.rules /etc/udev/rules.d/99-g15-led.rules
sudo udevadm control --reload && sudo udevadm trigger
# optional: lets `pkexec g15 power|fan` ask for a password through polkit
sudo install -Dm644 org.andeen171.g15.policy \
  /usr/share/polkit-1/actions/org.andeen171.g15.policy
```

Those two files are also what the `g15-cli` package installs, so delete the
hand-installed copies before switching to it — pacman will not overwrite a file
no package owns, and the install fails with `exists in filesystem`.

### Fan/power support (optional, needs root)

Fan boost and power modes go through the WMAX ACPI method via the `acpi_call`
kernel module:

```sh
sudo pacman -S acpi_call-dkms   # not acpi_call — see below
echo acpi_call | sudo tee /etc/modules-load.d/acpi_call.conf
sudo modprobe acpi_call
```

Prefer `acpi_call-dkms` over the prebuilt `acpi_call`: the prebuilt module only
matches the stock `linux` kernel, so the first time your distro boots a
different one (Omarchy switched to `linux-omarchy` on 2026-09-14) it silently
disappears — `g15 power <mode>` fails, and a UI that shows the mode
optimistically blinks it and falls back to the current one. Symptom check:

```sh
ls /proc/acpi/call || sudo modprobe acpi_call
# modprobe: FATAL: Module acpi_call not found in directory /lib/modules/$(uname -r)
```

`acpi_call-dkms` rebuilds for every installed kernel with headers.

### Secure Boot

Under Secure Boot the kernel is locked down and refuses any module it cannot
verify; `acpi_call-dkms` is signed by DKMS's own key, which the stock kernel
does not trust (`Lockdown: modprobe: unsigned module loading is restricted`).
Two ways out: a kernel that trusts the DKMS key (built locally with
`/var/lib/dkms/mok.pub` in `CONFIG_SYSTEM_TRUSTED_KEYS`), or a prebuilt module
signed with the kernel's own build key, the way Omarchy ships xpadneo and
v4l2loopback. Do **not** route fan/power through the in-kernel `alienware_wmi`
driver instead: its `performance` profile is AWCC's G-Mode path, and 0.4.0 doing
that wedged the EC (protocol.md, 2026-12-04).

## Protecting the controller

**Required on every install.** Anything that writes the SMBIOS keyboard-backlight
LED device will wedge the USB controller until a full power drain:

```sh
# stop systemd restoring a saved brightness into it at every boot
sudo systemctl mask 'systemd-backlight@leds:dell::kbd_backlight.service'
```

Then remove/disable anything else that touches `*::kbd_backlight` via
`brightnessctl` or sysfs. On Omarchy that means:

- in `~/.config/hypr/hypridle.conf` (Omarchy 3 and older): delete the listener
  that runs `brightnessctl -sd '*::kbd_backlight' set 0` on idle
- never bind keys to `omarchy-brightness-keyboard` — bind `g15` by absolute
  path instead. The lock screen calls `omarchy-brightness-keyboard off` a few
  seconds after locking, so **every idle/manual lock can wedge the
  controller**: on Omarchy 3 from `omarchy-system-lock`, on Omarchy 4 from the
  shell's lock plugin. A `~/.local/bin/omarchy-brightness-keyboard` shim
  (`off`→`g15 led off`, `restore`→`g15 restore`, else→`g15 led brightness
  cycle`) covers PATH callers, but **not** the Omarchy 4 lock path — the shell
  runs with `/usr/share/omarchy/bin` first. See [omarchy.md](omarchy.md)
- `/usr/lib/systemd/system-sleep/keyboard-backlight` writes it before every
  hibernate — delete it or add `[[ -e /sys/class/leds/dell::kbd_backlight ]] && exit 0`
  near the top

If the backlight stops responding and survives reboots: shut down, unplug AC,
disconnect the battery (or hold the power button 30 s with both removed), boot.
The `g15` CLI detects the wedged state and tells you.

The full Omarchy setup — including Fn-key/G-Mode key bindings and an hwdb
remap for the internal keyboard — is documented in [omarchy.md](omarchy.md).

## Usage

```
g15 led RRGGBB [brightness 0-100]   static color
g15 led pulse RRGGBB [speed]        breathe (speed 1-10, default 5)
g15 led morph RRGGBB RRGGBB [speed] morph between two colors
g15 led cycle [speed]               morph through the color spectrum
g15 led rainbow [speed]             moving rainbow across the 4 zones
g15 led brightness <0-100|cycle>    brightness; cycle = off -> 50% -> 100%
g15 led effect <name>               re-apply an effect with its saved colors
g15 led colors RRGGBB[,RRGGBB...]   set the current effect's color list
g15 led speed <1-10>                set the current effect's speed
g15 led off | on

sudo g15 power                      show power mode
sudo g15 power gmode                balanced|performance|quiet|battery|gmode
sudo g15 power toggle               gmode <-> previous mode (for the G key)
sudo g15 fan boost 0-100
sudo g15 info                       model, firmware, temps, fan rpm

g15 tui                             interactive panel (root for fan/power tab)
g15 waybar                          JSON for a waybar custom module
g15 status                          JSON for the omarchy bar plugin
g15 restore                         re-apply saved LED state (run at login)
```

Settings persist to `~/.config/g15/state`; `g15 restore` replays them (the
firmware loses its animation on every USB re-enumeration, so run it at login).
Sensors come root-free from the `alienware_wmi`/`dell_smm` hwmon.

## Desktop integration

### Keybind: the Fn keyboard-backlight key

Fn+F5 on the G15 emits kernel `KEY_F18` (scancode 0x69) — Dell handles it in
AWCC software on Windows, so there is no kbd-illumination keysym. XKB presents
it as **`XF86Launch9`**. Hyprland:

```
bind = , XF86Launch9, exec, g15 led brightness cycle
```

sway is identical; for X11 use `xbindkeys` with `XF86Launch9`.

### Keybind: the G-Mode key (Fn+F9)

Fn+F9 emits kernel `KEY_PERFORMANCE` (keycode 701, scancode 0x68). That's above
XKB's 8-bit keysym range, so there is no keysym — bind it by raw keycode
(evdev 701 + 8 = 709). Hyprland:

```
bind = , code:709, exec, sh -c 'notify-send "Power mode" "$(sudo -n g15 power toggle 2>&1)"'
```

`g15 power toggle` switches to gmode and back to whatever mode you were in
before, printing the new mode. It needs root without a password prompt:

```sh
echo "$USER ALL=(root) NOPASSWD: /usr/bin/g15 power toggle" | \
  sudo tee /etc/sudoers.d/g15-power-toggle && sudo chmod 440 /etc/sudoers.d/g15-power-toggle
```

### Autostart (restore LED state at login)

Hyprland: `exec-once = g15 restore` (Omarchy lua config:
`o.launch_on_start("g15 restore")` in `~/.config/hypr/autostart.lua`).

### Bar module

**Omarchy 4 (Quickshell shell) — the plugin.** Lives in its own repo now:
[andeen171/omarchy-g15](https://github.com/andeen171/omarchy-g15), a bar-widget
plugin (`io.github.andeen171.g15`) with CPU/GPU temps in the bar, and a panel
with temperature meters, power-mode chips, a fan-boost slider, and the whole
backlight — brightness, effect, speed, and the effect's color list with an HSV
picker (presets, hex field, hyprpicker eyedropper). Right click opens the TUI
for the same controls from the keyboard.

```sh
omarchy plugin add https://github.com/andeen171/omarchy-g15.git --enable
omarchy plugin enable io.github.andeen171.g15 left
```

It needs this CLI at 0.3.1 or newer, and checks: `g15 status` reports its
version, and the plugin disables the two privileged controls below that. Those
two (power mode, fan boost) run through `pkexec` on the absolute path the
polkit action names, so the shell's polkit dialog asks for a password instead
of needing a sudoers whitelist. polkit pins the executable but not its
arguments, so `g15` narrows the grant itself — invoked with `PKEXEC_UID` set it
runs `power <mode>` and `fan boost <0-100>` and refuses the rest of the CLI.
`sudo g15 …` and a root shell are unaffected.

Every read is `g15 status` — hwmon, the driver's platform profile, and the
state file, never the USB device — so polling can never wedge the controller.
Writes go through the CLI, which owns the USB protocol.

**Plain command module** (no plugin, or Omarchy 3): `g15 waybar` prints
waybar-style JSON — temps as the label, fans + power mode in the tooltip.

```json
{ "id": "g15", "type": "command", "exec": "g15 waybar", "interval": 5,
  "onClick": "omarchy-launch-or-focus-tui g15-tui" }
```

`omarchy-launch-or-focus-tui g15-tui` needs a `g15-tui` wrapper script on PATH
(`exec sudo g15 tui`) and a float rule in `~/.config/hypr/apps.lua`:

```lua
o.window("org.omarchy.g15-tui", { tag = "+floating-window" })
```

**Waybar** (or Omarchy 3 and older):

```jsonc
"custom/g15": {
  "exec": "g15 waybar",
  "return-type": "json",
  "interval": 5,
  "on-click": "alacritty --class=g15-tui -e sudo g15 tui"
}
```

### Example profile binds

```
bind = SUPER, F1, exec, g15 led 00ff88 && sudo g15 power quiet
bind = SUPER, F2, exec, g15 led rainbow 7 && sudo g15 power gmode
```

(`sudo` in binds needs a NOPASSWD sudoers entry for `/usr/bin/g15`, or route
power changes through the TUI instead.)

## Notes

- Only tested on a G15 5520 (Intel). The WMAX fan/power codes come from
  [dell-g-series-controller](https://github.com/cemkaya-mpi/Dell-G-Series-Controller);
  AMD models (AMW3 method) are attempted as a fallback but untested.
- The TUI's screen color picker uses `hyprpicker` (optional).
- MIT licensed. Protocol notes in [protocol.md](protocol.md) are the
  interesting part if you're porting this to another OS or tool.
