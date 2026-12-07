# G15 5520 keyboard LED protocol (decoded from AWCC captures)

**Status: WORKING (verified 2026-07-09).** The four stacked problems, each of
which masked the others:
1. Transport: control pipe only (HIDIOCSOUTPUT/HIDIOCGINPUT); interrupt EPs dead.
2. Color zones are 0x10–0x13, not 0–3 (dell-g-series-controller's bug).
3. Command 0x26 is DIMMING, inverted: 0 = full brightness, 100 = off.
4. Any write to /sys/class/leds/dell::kbd_backlight (SMBIOS→EC) wedges the
   controller until full power removal. Omarchy wrote it at boot (systemd-backlight,
   now masked), on idle (hypridle listener, now commented out), and on brightness
   keys (omarchy-brightness-keyboard — never call it on this machine).

Device: `187c:0550`, HID, no report IDs. 33-byte reports, first byte always `0x03`.

## Transport — the critical part

The firmware **only responds on the USB control pipe**: SET_REPORT (output, id 0)
to send, GET_REPORT (input, 33 bytes) to read the ack. The interrupt endpoints
exist but are dead — plain hidraw `write()`/`read()` sends into the void and never
gets a response. **This is why dell-g-series-controller fails on this machine.**

On Linux use the hidraw ioctls (kernel ≥5.11): `HIDIOCSOUTPUT` to send,
`HIDIOCGINPUT` to read. Buffer = 1 report-number byte (0) + 33 data bytes.
In Rust: hidapi's `send_output_report`... check it uses control pipe, else nix::ioctl.
Read the ack after every command — AWCC always does.

Two other gotchas vs dell-g-series-controller:
- Color zones are `0x10 0x11 0x12 0x13` (not 0–3). Dimming addresses all 20 zones `0x00`–`0x13`.
- Never `device.reset()` — the controller can wedge until a full EC reset
  (power button 30 s with AC + battery out).

## Commands (33 bytes, zero-padded, all start `0x03`)

```
03 20 02                                  # get platform -> ack 03 20 02 0e 07 14 (0x14 = 20 zones)
03 26 <dim> 00 14 00 01 .. 13             # DIMMING, inverted: 0x00 full, 0x32 half, 0x64 off
                                          # (fn capture cycle 00/64/32 = high/off/low)
03 21 00 <sub> <anim:u16>                 # animation ctl: 01 start-new, 02 finish-save,
                                          #   03 finish-play, 04 remove, 06 set-default
03 23 01 00 <count:u16... actually 00 <n>> <zones...>   # start series (loop=01)
03 24 <action> [<action>] [<action>]      # add up to 3 chained 8-byte actions
```

Action = 8 bytes: `<effect:u8> <duration:u16be> <tempo:u16be> <R> <G> <B>`
(effect: 00 static, 01 pulse, 02 morph). More than 3 actions → send more `03 24` packets.

## Captured sequences (what AWCC actually sends)

Apply color/effect NOW (AWCC uses this for everything, incl. previews —
it never saved to a persistent slot in the whole session):

```
03 21 00 01 ff ff                  # start new RUNNING animation (id 0xffff)
03 23 01 00 04 10 11 12 13         # series over the 4 keyboard zones
03 24 00 07 d0 00 fa RR GG BB      # static color (dur 2000, tempo 250)
03 21 00 03 00 ff                  # finish-play RUNNING (id 0x00ff)
```

Effect variants observed in the `03 24` slot:
- pulse:    `01 07d0 0064 RGB`
- morph 2-color: `02 05dc 0064 RGB1` + `02 05dc 0064 RGB2` chained
- spectrum: seven `02 0282 000f RGB` actions across 3 packets
- wave: per-zone series (`03 23 01 00 01 <zone>`) each with the same morph
  chain (`02 01ac 000f RGB` ×7) rotated by zone

Brightness change (Fn key or slider): `03 20 02` then `03 26 <dim> 00 14 <20 zones>`.

Persistent (survives reboot) — from elc protocol, not exercised by AWCC in capture:
same as above but anim id `0x0061` (DEFAULT_POST_BOOT), `02` finish-save instead of
`03` finish-play, then `03 21 00 06 00 61` set-default.

## Wedged-controller signature

Command parser stays alive — GET_VERSION (fw 1.1.12), GET_STATUS, GET_PLATFORM all
answer correctly — but LEDs never change and **acks are verbatim echoes of the full
command** (e.g. dim ack = `03 26 64 00 14 00 01 02...`). A healthy controller
returns short status acks (`03 26 64 00 00...`, `03 23 00`, `03 24 00`) as seen in
the working Windows fn-trigger capture. Echo-style acks = wedged.

Recovery: `USBDEVFS_RESET` ioctl on /dev/bus/usb/BBB/DDD flipped the acks back to
healthy style (firmware restart) — **once**. On the 2026-07-10 wedge it did not:
repeated USBDEVFS_RESET, root-hub port power cycle (`usb3-port7/disable`), and
re-enumeration all left echo-mode acks intact, so the state lives on the EC's
standby rail, not the USB function. Hard fallback: EC reset — power btn 30 s with AC
and battery disconnected; the wedge survives warm reboots and even S5 (5 V standby).
Wedge trigger is still unconfirmed: candidates are the enumeration port reset at
Linux boot, OpenRGB probing it, or the old device.reset() experiments.

**Prime suspect for the wedge trigger (2026-07-09): writes to
`/sys/class/leds/dell::kbd_backlight`** (dell-laptop → SMBIOS → EC). Evidence:
backlight survives initramfs/LUKS (USB enumerated, no SMBIOS activity) and dies
right when systemd-backlight restores the saved value (t+25.8 s, the "login"
moment); controller found wedged on a boot where no user apps ran; Windows never
wedges and AWCC never touches SMBIOS (Fn+F5 is AWCC software sending USB dim —
the fn-trigger capture proves it). Writers on omarchy: systemd-backlight restore
at boot, hypridle idle listener (330 s), omarchy-brightness-keyboard keybind.
All must be disabled: hypridle listener commented out in ~/.config/hypr/hypridle.conf,
systemd unit masked (`systemctl mask 'systemd-backlight@leds:dell::kbd_backlight.service'`),
never run brightnessctl against `*::kbd_backlight`. Fourth writer found 2026-07-13:
`/usr/lib/systemd/system-sleep/keyboard-backlight` (omarchy's ASUS hibernate fix)
runs `brightnessctl -d *kbd_backlight* set 0` pre-hibernate — was non-executable
here so it never fired, but it's now guarded with an early exit on dell hardware.

**2026-07-10 wedge — SMBIOS writers ruled out for this instance.** Wedged again
with the systemd unit still masked, hypridle listener still disabled, LED trigger
`[none]`, and zero kbd_backlight/brightnessctl journal entries. New activity that
day: WMAX power-mode toggling (`0x15` mode set + `0x25` G-mode flag, ~6 switches
balanced<->gmode) and physical Fn+F9 (KEY_PERFORMANCE) presses. Sleep/hibernate
ruled out for this instance (journal shows zero suspend/hibernate cycles since
2026-07-09). A wedge watchdog (`~/.local/bin/g15-wedge-watch`, systemd user
timer, every 2 min) logs transitions to `~/.local/state/g15-wedge-watch.log`
and snapshots the journal + g15 state on OK→WEDGED. It did its job — it caught
the trigger below — but was then **disabled 2026-07-14 for false-positive
alerts** (transient ack mismatches that flip back OK on the next probe; a real
wedge never does). Re-arm it when hunting a new wedge trigger:
`systemctl --user enable --now g15-wedge-watch.timer`, or one-shot probe with
`~/.local/bin/g15-wedge-watch` and read the log. Treat only a *persistent*
WEDGED (multiple probes, no OK flip) as real.

**2026-07-13 — TRIGGER CAUGHT: the idle-lock path.** The watchdog nailed it on
its first day. Timeline: probe OK 17:48:35 → hypridle idle chain fires
(`omarchy-launch-screensaver` 150 s, `omarchy-system-lock` 152 s) at 17:50:00 →
`omarchy-system-lock` runs `omarchy-brightness-keyboard off` 3 s after hyprlock
starts, i.e. `brightnessctl -sd dell::kbd_backlight set 0` — and the kernel logs
a `dell-privacy` WMI event at exactly 17:50:03 (the SMBIOS call) → probe WEDGED
17:50:35. This 5th writer hides inside the lock script, so every idle-lock (or
manual lock) wedged the controller — which also explains the 2026-07-10 wedge
(machine idle-locked while unattended) and likely exonerates the WMAX G-mode
path. A Hyprland/compositor crash 2 min later (17:52:47, after an NVIDIA "HDMI
FRL link training failed") was unrelated to the wedge. Fix (update-proof): a
shim at `~/.local/bin/omarchy-brightness-keyboard` reroutes off/restore/cycle
to `g15` (USB path), and `~/.config/uwsm/env` prepends `~/.local/bin` to PATH
so it shadows omarchy's copy in every session process (all callers use the bare
name). The omarchy repo stays pristine, so updates pull cleanly. Blacklisting
`dell_laptop` (which creates the LED) was rejected: it also provides the
battery charge-control thresholds in use here. The 2-min watchdog stays as the
tripwire for any new writer.

**2026-09-06 — wedged again on lock; Omarchy 4 defeated the shim.** Three locks,
`brightnessctl` save file (`$XDG_RUNTIME_DIR/brightnessctl/leds/dell::kbd_backlight`)
rewritten at 15:05 during the lock, probe = echo-mode acks. The writer is still
`omarchy-brightness-keyboard off`, now fired by the Quickshell lock's blank timer
(`shell/plugins/lock/Service.qml`). What changed: `default/hypr/envs.lua`
unconditionally puts `$OMARCHY_PATH/bin` at PATH position 1, so the `~/.local/bin`
shim lost; `~/.config/uwsm/env` (the old ordering) no longer exists; and the shim,
`bindings.lua` and `g15-wedge-watch` still pointed at `~/.cargo/bin/g15`, which is
gone (package build lives at `/usr/bin/g15`). Fix: `~/.config/hypr/hyprland.lua`
re-sets `hl.env("PATH", ~/.local/bin:$PATH)` right after
`require("default.hypr.omarchy")` — last `env` wins in Hyprland — and all three
scripts use `/usr/bin/g15`. Check after any Omarchy upgrade:
`env -i PATH="$(tr '\0' '\n' </proc/$(pgrep -x quickshell)/environ | sed -n 's/^PATH=//p')" bash -c 'command -v omarchy-brightness-keyboard'`
must print the `~/.local/bin` shim. File perms cannot guard this: `brightnessctl`
writes through logind (`org.freedesktop.login1 SetBrightness`), i.e. as root.

**2026-12-04 — EC wedge after 0.4.0 started writing through alienware_wmi.**
Secure Boot (lockdown) had been refusing the unsigned `acpi_call-dkms` module
since at least 2026-11-30, so `g15 power`/`fan boost` had been failing without
touching the EC. 0.4.0 (2026-12-03) moved those writes to the in-kernel
`alienware_wmi` driver (platform_profile + hwmon `fan*_boost`), so for the first
time in days they reached the EC: one fan-boost test (fan2/GPU did not spin up
at boost 30, the first symptom), then `gmode`, `toggle`, `balanced` on 12-03
and `gmode` on 12-07. Every profile change also made the NVIDIA driver log
`PlatformRequestHandler failed to get platform power mode from SBIOS`. After a
normal shutdown on 12-04 (not a hibernate: lockdown also refuses hibernation,
so no sleep hook ran) Windows showed the GPU fan stuck off and the keyboard
controller wedged; only a full power drain (battery out) recovered both. No
`dell::kbd_backlight` write was logged in any boot. alienware_wmi was the only new EC writer,
and it is AWCC's path: its `performance` profile is G-Mode via the Game Shift
toggle, the same AWCC behaviour g15 exists to avoid. 0.4.1 stopped the writes;
0.4.2 goes back to the acpi_call WMAX sequence, which needs a kernel that
trusts the DKMS signing key under Secure Boot (README, *Secure Boot*).
Also found while auditing: the omarchy `system-sleep/keyboard-backlight` hook
had lost its Dell guard (rewritten 2026-09-08, executable again) and the
autostart `g15 restore` still pointed at `~/.cargo/bin/g15`; both fixed.

Working reference: `led-test.py` (`python3 led-test.py RR GG BB [dim]`, no root
needed with the uaccess udev rule / existing ACL on /dev/hidraw0).
