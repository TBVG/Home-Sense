## What the app is

It watches your home without cameras. It uses your computer's Wi-Fi and, if you want, its speaker and microphone. Everything stays on your computer.

## How it works

1. You walk around with your laptop and click where you stand on a grid.
2. At each spot, the app records the Wi-Fi signals it hears.
3. From these, it builds a map of your home.
4. Later, it watches for signals that jump around. That means something is moving.
5. If you turn on sound, it also listens for echoes.

## What is built

**Map and views**

- A 3D map you can turn and zoom.
- A flat top view.
- Several floors, shown one at a time or stacked.
- Walls and furniture you place yourself. The app cannot see them.
- A button to mark where the computer sits.

**Sensing**

- Live Wi-Fi signal list.
- Likely thick walls, shown with a confidence level.
- A guess of which spot and floor the computer is on.
- Movement in the house, from Wi-Fi.
- Doors and windows: open, closed or unknown, after you train them.
- Sound: wall distances, motion, breathing, and Heart rate.

**Where is the movement?**

- An amber cloud shows the likely area.
- A bigger cloud means less certainty.
- It uses Wi-Fi links and the sound distance.
- It follows the movement over time, so the spot is steadier than any single guess.
- With weak evidence, it shows a ring.

**Person or pet?**

- You tap Person, Pet or Other when movement is seen.
- After a few examples, it says "likely person" or "likely pet".
- Before that, it says unknown.

**Away mode**

- Press Arm when you leave.
- It alerts you on movement, changes, sound motion, or a door opening.
- Each alert shows its evidence.
- You can mark each alert real or false.
- It warns you if it stops working.

**Linking your devices (optional)**

- Off by default. Use it if you have several of your own devices.
- Devices share short summaries only: movement yes or no, how disturbed each Wi-Fi link looks, and alerts.
- Weak signals from several devices add up, so more of the house is watched.
- Router names are scrambled before they are shared, so your neighbours' networks stay private.
- Devices learn which routers cannot be trusted, like a phone hotspot, and ignore them.
- Everything is encrypted with a pairing code that you type in yourself.
- If a device is lost, replace the pairing code. Old devices are cut off at once.
- Spare computers can join as sensors with the small `home-sensor` program. It has no window, no sound and no microphone. See `docs/SENSOR.md`.
- An Android sensor app is in the `android` folder. It is written and its core is tested, but it has not been run on a real phone yet. See `android/README.md`.

**Privacy and safety**

- Data is encrypted on your computer.
- The app makes no internet connections. If you turn linking on, it only talks to your own devices on your home network.
- There is a Pause button.
- Pet-safe mode makes the sound quieter and shorter.
- There is also a quiet-hours setting.
- You can have several houses, plus backups.

## Install

Ready-made downloads are on the Releases page of the project.

- **Windows:** run the installer.
- **macOS:** open the disk image and drag the app to Applications.
- **Linux:** unpack the archive and run `./install.sh`.

The first Windows and macOS releases are not signed yet, so your computer may show a warning the first time. Choose to open it anyway.

## Small flats

- One router counts as one source.
- Neighbours' routers add extra directions.
- Two usable networks are enough to judge movement.


## What is to come

- Replace the movement cloud with a human or pet shape, depending on what the app thinks it is most likely to be.
- Remove the need to manually tap Person or Pet.
- Better functioning of breathing and heart rate.
- Testing the Android app on real phones, and fixing what that finds. iPhones do not let apps read Wi-Fi signals, so an iPhone app would be very limited.
- Signed installers, so Windows and macOS stop showing warnings.
- Improved sensing.
