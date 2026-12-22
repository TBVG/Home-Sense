# Home Sensor for Android

A small Android app that adds your phone to your linked devices. It reads the Wi-Fi signals the phone can hear and shares short, encrypted summaries with your other devices on your home network. It uses no microphone and no camera, and nothing goes to the internet.

It works like the `home-sensor` program for computers (see `docs/SENSOR.md`), and talks the same link protocol (`docs/LINK_PROTOCOL.md`).

## Get the app onto your phone

**Option 1: Android Studio (most reliable).**
1. Install Android Studio and open this `android` folder. Let it finish syncing. If it offers to create or update the Gradle wrapper, accept.
2. On the phone, turn on Developer options and USB debugging, plug it in, and press Run.

**Option 2: build the APK with GitHub.** Push the project to GitHub. The "android" workflow builds `app-debug.apk` and attaches it to the run. Copy it to the phone and open it (Android will ask you to allow installing from that source).

**Option 3: command line.** With the Android SDK installed and Gradle 8.7 or newer: `gradle -p android assembleDebug`. The APK is in `android/app/build/outputs/apk/debug/`.

Android 8.0 or newer is needed.

## Set it up

1. In the main app, copy the pairing code (Settings, Link my other devices). Turn on "Share my house plan and Wi-Fi measurements".
2. Open Home Sensor on the phone. Type the pairing code, a name, and the address of your main computer (for example `192.168.1.20`).
3. Press Start. Allow Precise location when asked (Android treats Wi-Fi signal strength as location) and allow notifications.
4. Switch **Location** on in the phone's quick settings. Android hides Wi-Fi details while it is off.
5. Press "Allow running in the background" and allow it.
6. The phone should appear in the main app's list of linked devices. The "Wi-Fi teamwork" line then counts its links.

The phone needs about 10 minutes to learn how its connection normally behaves before the quick link counts. Until then it shows "learning".

## For best results

- Leave the phone plugged in and in one place, like a spare computer. It is a sensor, not something to carry around.
- Keep it connected to the same Wi-Fi as your other devices.
- Android slows down Wi-Fi readings when the screen is off. The app keeps the screen on while it is open on screen, which gives the best readings. With the screen off it still works, but with fewer readings.
- Some phone makers (Xiaomi, Huawei, Samsung and others) stop background apps aggressively. If the sensor stops after a while, look for "battery" or "autostart" settings for the app and allow it. dontkillmyapp.com lists the steps per brand.

## What it shares

Only these, encrypted with your pairing code:

- Whether its Wi-Fi sees movement (yes, no or not sure).
- How disturbed each Wi-Fi link looks, with router names scrambled.
- Which routers it has learned to distrust.

It never shares raw signal values or network names.

## Limits you should know about

- Android lets an app scan other networks only a few times every couple of minutes. So the phone sees other networks more slowly than a laptop. Most of its value is the router it is connected to.
- You can turn this limit off in Developer options ("Wi-Fi scan throttling") for testing.
- iPhones cannot do this at all: iOS does not let apps read Wi-Fi signal strength.
- The pairing code is stored on the phone for this app only. Backups are switched off for the app.

## What has and has not been tested

Tested on a computer (`gradle -p android test`, or see the files in `app/src/test`):
- The encryption, packet format, scrambled router names and pairing code match the Rust code. Packets made by the Rust code open in the app's code, and the other way round, including over real network connections to the real `home-sensor` program.
- The Wi-Fi analysis gives the same answers as the computer version on the same test data.

**Not tested: the Android parts** (the screen, the background service and reading Wi-Fi from Android). They have never been run on a real phone, and they were only checked against stand-ins for the Android classes. Expect to find problems on the first run. If something fails, the red text on the screen says what Android refused, and `adb logcat` shows details.

## Layout

- `app/src/main/java/org/homeawareness/sensor/core/` has everything that does not need Android: encryption, packets, messages, Wi-Fi analysis and the network node. This is what the tests cover.
- `MainActivity.kt`, `SensorService.kt`, `Prefs.kt` and `SensorState.kt` are the Android parts.
- `app/src/test/resources/vectors.txt` is made by `cargo run -p link --example android_interop -- gen` in the Rust project. Run it again if the protocol ever changes.
