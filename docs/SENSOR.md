# Using a spare computer or phone as a sensor

One computer sees a few Wi-Fi links. A second and third device in other rooms see different ones, and movement that
disturbs several links at once is much less likely to be a fluke.

## Spare computer (`home-sensor`)

1. In the app: **Settings > Linked devices**, turn linking on and note the pairing code.
2. Put the spare computer in another room, on the **same home network**, plugged in, with sleep turned off.
3. Run it:

       home-sensor --name "Bedroom PC"

   It asks for the code. To start it unattended, put the code in a file only you can read and use
   `--code-file FILE`. (`HOMESENSE_CODE` also works.)

Linux needs the `iw` or `nmcli` command. Nothing is stored on the sensor.

| Option | Meaning |
|---|---|
| `--name NAME` | shown in the app (up to 32 bytes) |
| `--code-file FILE` | read the pairing code from a file |
| `--port N` | UDP port, default 47653 (all devices must match) |
| `--peer IP:PORT` | also send straight to this address, if your network blocks broadcast |

The app itself reads `HOMESENSE_LINK_PORT` and `HOMESENSE_LINK_PEERS` (comma separated) for the same purpose.

## Android phone

See `android/`. Open that folder in Android Studio and run it on a phone with Android 9 or newer. Grant location
(Android requires it for Wi-Fi scans) and type the pairing code. Android limits scans to about 4 every 2 minutes
unless you turn off **Wi-Fi scan throttling** in Developer options.

**The screens and background service have only been compiled, never run on a phone.** `android/interop/run.sh`
checks the shared core against the Rust code on a desktop.

## What is sent

Every 5 seconds, by UDP on the local network: the device's name, and for up to 48 routers a scrambled name, a
disturbance level and a signal strength. Everything is encrypted with a key derived from the pairing code. No network
names or router addresses are sent. The code is never sent.

## The team rule

* Movement needs at least two disturbed links, making up at least a quarter of all links, with two or more devices.
* If only one router is changing and every device that hears it sees that, it is treated as a router fault. **So a home
  where the devices hear only one router cannot detect movement this way.**
* A router that keeps changing while everything else is calm (a phone hotspot) is learned as noisy after about ten
  minutes of scans, and all devices ignore it. Learning needs at least three routers.

## If it does not work

* "Different pairing code nearby": type the current code on that device.
* Devices not seeing each other: check they are on the same network (guest networks usually isolate devices), allow
  UDP 47653 through the firewall, or use `--peer`.
* Clocks must agree to within 2 minutes.

## Replacing the code

**Replace the pairing code** in the app cuts off every device with the old code. Type the new code on each one you
want to keep. Already-paired copies of the app have a box for this.
