# home-sensor: add a spare computer as a sensor

`home-sensor` is a small program with no window. It adds one more device to your linked devices. It reads the Wi-Fi signals the computer can hear and sends short summaries to your other devices. It uses no microphone and no speaker, and it does not need a screen.

The main app combines what every device sees. Weak signals from several devices add up, so more of the house is watched. This costs nothing if you already have a spare computer, such as an old laptop that stays at home.

## What it shares

- Whether its Wi-Fi sees movement (yes, no or not sure).
- How disturbed each Wi-Fi link looks, with the router names scrambled using your pairing code.
- Which routers it has learned to distrust.

It never shares raw signal values or the names of any network. Everything is encrypted with your pairing code and stays on your home network.

## Set it up

1. In the main app, open Settings, then Link my other devices. Create a pairing code, or use the one you have.
2. On the spare computer, run (use your own code and the main computer's address):

       home-sensor --code "<pairing code>" --name "Hall" --peer 192.168.1.20

3. The sensor appears in the main app under "Devices heard from". If you turn on "Share my house plan and Wi-Fi measurements", the main app also uses its links.

You can set the code once in the environment instead: `HOME_SENSOR_CODE`. `--peer` can be repeated, and one side is enough.

## Keep it running

- **Linux:** copy `packaging/linux/home-sensor.service` to `~/.config/systemd/user/`, put your code and address in it, then run `systemctl --user enable --now home-sensor`.
- **Windows or macOS:** add the command to your startup items, or run it in a terminal.

The computer needs a working Wi-Fi adapter. On Linux it uses `iw` and `nmcli`, which most distributions already have.

## If a sensor is lost or stolen

Replace the pairing code in the main app. The sensor can then neither read nor send anything. Run it again with the new code.

## Phones

- **Android:** an app is written, in the `android` folder (see `android/README.md`). The encryption, packets and Wi-Fi analysis are tested against this project's code. The Android parts, meaning the screen and background service, have never been run on a real phone, so expect problems on the first try. Android only lets apps scan other networks a few times every couple of minutes, so most of what a phone adds is the router it is connected to.
- **iPhone:** apps are not allowed to read the signal strength of Wi-Fi networks, so an iPhone could not do much.
