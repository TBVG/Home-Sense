<p align="center"><img src="crates/ui/assets/icon.png" width="128" alt="Home awareness icon"></p>

# Home awareness

## What the app is
It watches your home without cameras.
It uses your computer's Wi-Fi card. You can also let it use the speaker and microphone.
Everything stays on your computer. By default it makes no network connections.
If you want, you can link several of your own devices on your home network (see "Several devices" below). That is your choice. It is off unless you turn it on.

## How it works
1. You walk around with your laptop and click where you stand on a grid.
2. At each spot the app records the Wi-Fi signals it hears.
3. From these it builds a map of your home.
4. Later it watches for signals that jump around. That means something is moving.
5. If you turn on sound, it also listens for echoes.
6. It puts these together to show roughly where the movement is.

## What is built
**Map and views**
- A 3D map you can turn and zoom. Front walls can be cut away so you see inside.
- A flat top view, which fits your house.
- Several floors, shown one at a time or stacked.
- Walls and furniture that you place yourself. The app cannot see them.
- A button to mark where the computer sits.
- Estimated router positions, shown on the map.
- A "watched area" view. It shows in green which parts of the floor this computer can watch, and leaves the blind spots plain. It is a guess from where the routers are and how far sound reaches.
- A tip for where to put the computer. It only suggests a move when the guess says it would clearly help. Often it says nothing would.

**Sensing**
- A live list of Wi-Fi signals.
- Likely thick walls, with a confidence level.
- A guess of which spot and floor the computer is on.
- Movement in the house, from Wi-Fi. It reads the router you are connected to about twice a second. That is far better than scans, which only arrive every 5 to 15 seconds.
- Doors and windows: open, closed or unknown, after you train them.
- Sound: wall distances, motion, breathing. Heart rate is experimental.
- Sound motion and breathing use the phase of the echo, not only its strength. This is more sensitive.
- Sound motion adds up echoes over a slice about as wide as the chirp can resolve (about 4 cm). This catches fainter movers.

**Where is the movement?**
- A person or pet symbol shows the likely spot. A grainy halo shows how unsure the app is.
- A bigger halo means less certainty.
- It uses Wi-Fi links and the sound distance.
- It only places a person inside the area you mapped, plus 1 metre.
- If it does not know what is moving, or the area is too spread out, it shows just the grainy cloud.
- With weak evidence it falls back to a ring at the sound distance.

**Person or pet?**
- The app learns this by itself. It saves each movement it sees.
- When it sees two clear sizes of mover, it calls the bigger one a person and the smaller one a pet.
- If it only ever sees one size, it assumes a person, with low confidence.
- You never have to tap. You can correct it if it is wrong.
- Your corrections always win.
- A guess from size never silences an alert. Only movement you taught it about can be ignored.

**Away mode**
- Press Arm when you leave.
- It alerts you on movement, lasting changes, sound motion, or a door opening.
- Each alert shows its evidence.
- You can mark each alert real or false.
- It warns you if it stops working, for example if Wi-Fi fails or the computer sleeps.

**Several devices (optional)**
- One computer cannot watch a whole house. It sees movement near the signal paths to its routers, and sound reaches only a few metres. Rooms away from both are blind spots.
- You can run the app on more than one computer. Each watches its own area. Link them in Settings, under "Link my other devices".
- It is off by default. You choose to turn it on, and you can always use one device alone.
- Pair the devices with a code: make a code on one device and type it on the others. Add the address of one device (for example 192.168.1.20) on another.
- Linked devices share short summaries only: movement yes or no, who, roughly where, alerts, and Arm or Disarm. They never share raw Wi-Fi or sound readings.
- An alert on one device shows on all of them, named after the device that saw it. Arming Away mode on one can arm the others.
- **Team mode.** Linked devices work as a team on one shared house plan:
  - A device that you mark on the plan shows as a blue diamond on the others, and the watched areas of all devices are added together in "Show watched area".
  - When two or more devices on the same floor hear the same movement, the app crosses their distance circles to find the place. Two circles cross in two places, so it needs a third device, the edge of the mapped home or the Wi-Fi estimate to choose. If it cannot choose, it shows the cloud as before.
  - Movement seen by one device shows on all of them, with the name of the device and where it was.
- **The house plan is shared automatically.** You do not export or import anything.
  - Linked devices share the floors, walls, furniture, doors and windows, and the Wi-Fi measurements ("spots"). A new device that links gets the whole map within seconds, with no mapping.
  - The newest edit wins. If you change the plan on one device, the others take it. An empty plan never replaces a real one.
  - Measurements from another device are marked with that device's name. Your own measurements are never deleted. Different radios can read a few dB apart, so the measurements from another device are a little less exact.
  - These stay on each device, because they depend on its own position and hardware: where this computer is (use "Mark this computer" on each one), door and window training, sound room scans, and what it learned about people and pets.
  - "Undo the last plan sync" in Settings puts the previous plan back. The undo is kept only until you close the app. You can switch plan sharing off in the same place.
  - The plan travels in small encrypted packets, and lost packets are asked for again. A plan with a few hundred measurements is a few dozen packets.
- Sound only reaches a few metres, so the circles of two devices overlap only when both are near the movement.
- It stays on your home network. Addresses that are not on your local network are refused. Nothing goes to the internet or to any server.
- Everything is encrypted and signed with the key from your pairing code. Stranger packets, old packets and copied packets are dropped.
- Phones are not supported yet.

**Privacy and safety**
- By default the app makes no network connections. If you turn on linking, it talks only to your own paired devices on your home network.
- Data is encrypted on your computer.
- There is a Pause button.
- Ultrasound may bother pets. Pet-safe mode makes it quieter and shorter. There is also a quiet-hours setting.
- You can have several houses. You can export encrypted backups.

## Small flats
- One router counts as one source, even if it shows several networks.
- Neighbours' routers add extra directions.
- Two usable networks are enough to judge movement.
- The router you are connected to is read twice a second. In a flat this is your best Wi-Fi link.
- Strong signals count for more than weak ones.
- Put the computer so the line to your router crosses the area you care about.

## No fake data
This project has no fake, sample or made-up data. Anything it cannot measure shows as `--`.
Furniture and walls show only where you place them.
The tests in the project are tiny math checks on pure functions.

## What is weak or unproven
- Location is coarse, a few metres at best. With one computer it is coarser.
- One computer covers only part of a house. On made-up homes it caught a pacing person about 60 to 95% of the time in a flat or studio, and about 20 to 40% in a 3-floor house. Adding devices helped step by step: 6 devices reached about 45% there. Team location was a little better when it worked (0.7 to 1.6 metres off, against about 1.9 for one device), but it found a single place in only a minority of walks, because two devices rarely hear the same movement at once. Real homes will differ.
- The floor guess can be wrong. Marking the computer on the map avoids this.
- Breathing and heart rate are experimental. Heart rate is almost always `--`.
- Person versus pet is a guess from size.
- Wi-Fi alone catches only a minority of movement at a low false-alarm level. Sound is much better when it is on.
- Wi-Fi movement needs tens of minutes of history before it can judge.
- Sound gives a distance but no direction. So one computer often cannot say where someone is.
- Sound only sees a person within a few metres, and a small pet only when it is very close.
- Routers of neighbours are placed only roughly, often 2 to 3 metres off.
- If you change the sound code, learned person and pet sizes may need to be learned again.


## How to run it
You need Rust 1.81 or newer. Get it at https://rustup.rs.
Unzip the project, open a terminal in the project folder, and run: `cargo run --release -p home-awareness`
The first build takes a few minutes. After that it starts fast.
To build a program you can start later, run `cargo build --release -p home-awareness`. The program is then in `target/release/`.

**Windows (10 or 11)**
1. Install the Visual Studio Build Tools with "Desktop development with C++".
2. Install Rust from https://rustup.rs and open a new PowerShell window.
3. Go to the project folder and run `cargo run --release -p home-awareness`.
4. Turn on Location services if Wi-Fi scanning is blocked (Settings, Privacy, Location).
5. Allow microphone access if you want sound.
6. The program is `target\release\home-awareness.exe`. Double-click it to start later.

**macOS (11 or newer)**
1. Run `xcode-select --install` once.
2. Install Rust from https://rustup.rs and open a new Terminal window.
3. Go to the project folder and run `cargo run --release -p home-awareness`.
4. Wi-Fi network names need Location permission. A plain program may be refused until it is bundled as an app. Without it, you see signal strength but no names.
5. Allow microphone access when macOS asks.

**Linux (Ubuntu, Debian, Fedora, Arch)**
1. Install the build tools and libraries.
   - Ubuntu or Debian: `sudo apt install build-essential pkg-config libasound2-dev libdbus-1-dev libxkbcommon-dev libgl1-mesa-dev`
   - Fedora: `sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel dbus-devel libxkbcommon-devel mesa-libGL-devel`
2. Install `iw` and NetworkManager. Wi-Fi scanning uses them.
3. A keyring such as GNOME Keyring or KWallet must be running. The app keeps its encryption key there.
4. Install Rust from https://rustup.rs, then run `cargo run --release -p home-awareness` in the project folder.
5. Allow microphone access if you want sound.

**If something does not work**
- "No Wi-Fi adapter was found": check that Wi-Fi is on, and that Location (Windows, macOS) is allowed.
- The encrypted store cannot open on Linux: log in to a desktop session that starts GNOME Keyring or KWallet.
- Sound self-test failed: the speaker or microphone may block ultrasound, or the volume is too low. Raise the volume and try again.

## First steps
1. Accept the consent screen.
2. Press **Map this house**, name the floor, and press Start.
3. Stand somewhere, click that spot on the grid, and hold still until it saves. This takes 20 to 40 seconds.
4. Move about one metre and repeat across the floor.
5. Press **Finish mapping**. Use **Mark this computer** to show where it sits.
6. Place doors, windows, walls and furniture if you like.
7. Press **Arm** when you leave.


**Apartment**
- Away mode armed, a person walking (top view):
![Apartment, person walking](docs/test-screens/01_apartment_away_armed_person_walking_top.png)
- A pet moving. The pet symbol is shown:
![Apartment, pet](docs/test-screens/02_apartment_pet_phase_top.png)
- The bedroom door opened. It shows as open, and a "something changed" alert appears:
![Apartment, door opened](docs/test-screens/03_apartment_door_opened_change_alert.png)
- The alert log:
![Alert log](docs/test-screens/04_apartment_alert_log.png)
- 3D view with the front walls cut away:
![3D cut-away](docs/test-screens/05_apartment_3d_cutaway_walls.png)
- "Show watched area": green is where this computer can watch. The rest is a blind spot. The bedroom on the right is mostly blind for this computer:
![Watched area](docs/test-screens/06_apartment_watched_area_view.png)

**Big house, 3 floors, with a mesh node**
![Big house, person moving](docs/test-screens/07_big_house_mesh_person_moving_top.png)
![Big house, stacked floors](docs/test-screens/08_big_house_mesh_stacked_3d.png)

**Big house, one router only**
![Big house, one router](docs/test-screens/09_big_house_one_router_person_moving_top.png)

**Studio, only people live there**
- A person moving:
![Studio, person](docs/test-screens/10_studio_person_moving_top.png)
- A pet moving. The app still says person, because it has never seen a pet there. This is expected:
![Studio, pet phase](docs/test-screens/11_studio_pet_phase_person_symbol_expected.png)

**Switching houses.** The same window after switching from the studio to the big house. Sound restarts by itself.
![House switch](docs/test-screens/12_house_switch_studio_to_big_house_mesh.png)

**Linking devices (optional)**
- Settings, with linking switched on and a pairing code made. Type the code on your other devices:
![Settings, link devices](docs/test-screens/13_settings_link_devices_pairing.png)
- A second computer that started with no map. A few seconds after linking it has the whole plan, taken from the first computer, and works as a team member:
![New device after plan sync](docs/test-screens/17_new_device_after_automatic_plan_sync.png)
- Two linked copies on the same house plan, one in the living room and one in the bedroom. Each shows the other as a team member, the other's movement and alerts, and arming one armed the other:
![Living room laptop](docs/test-screens/14_two_devices_living_room_laptop.png)
![Bedroom laptop](docs/test-screens/15_two_devices_bedroom_laptop.png)
- "Show watched area" on the living room laptop with the bedroom laptop as a team member. The watched part grows from about 56% to about 71% of the floor, and the bedroom is now covered:
![Team watched area](docs/test-screens/16_team_watched_area_two_devices.png)

## Folder layout
- `crates/scanner`: Wi-Fi scanning for each system.
- `crates/audio`: speaker and microphone, echoes.
- `crates/analysis`: all the logic. No screen code.
- `crates/storage`: encrypted files and the keychain.
- `crates/link`: the optional link between your own devices.
- `docs/`: the link protocol, and the test screens.
- `crates/ui`: the app window.

## License
- The code is under the GNU Affero General Public License v3.0 or later. See `LICENSE` and `NOTICE`.
- The link protocol description in `docs/LINK_PROTOCOL.md` is under the Apache License 2.0. See `docs/LICENSE-APACHE-2.0.txt`. Anyone may build compatible devices from it.
- A commercial licence is available for companies that cannot use the AGPL. See `COMMERCIAL-LICENSE.md`.
- If you want to contribute, read `CONTRIBUTING.md` first. Every contribution needs the short agreement in it.
- The names and logos are not covered by these licences.
- Copyright holder: TBVG. For licence questions write to tariq.biviji@gmail.com.
