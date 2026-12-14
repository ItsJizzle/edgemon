# EdgeMon

<img src="assets/icon.png" width="96" alt="EdgeMon icon">

A slim, edge-docked system monitor. So far: live sensor cards you can choose and reorder, a clock, a music card and a choice of themes, for Linux (KDE) and, newer, the Mac.

## Download

Get the files from the [latest release](https://github.com/ItsJizzle/edgemon/releases/latest). The repo is private, so sign in to GitHub first.

| Your computer | File |
|---|---|
| Mac with an Apple chip | [EdgeMon.dmg](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon.dmg) |
| Linux (KDE Plasma on Wayland) | [EdgeMon-x86_64.AppImage](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon-x86_64.AppImage) |

**Mac**

1. Open `EdgeMon.dmg` and drag EdgeMon onto Applications.
2. Open EdgeMon. macOS will block it, because it is not signed with a paid Apple account.
3. Open System Settings > Privacy & Security, scroll down and click **Open Anyway**.
4. The strip appears at the right edge of the screen. There is no Dock icon.

If a second warning names `media.dylib`, that is EdgeMon's music helper. Allow it in the same place, then quit EdgeMon and open it again.

**Linux**

If you already run EdgeMon from the source folder, quit that first, or opening the download just brings up the old one.

1. Right-click the downloaded file > Properties > Permissions, and tick the box that lets it run as a program.
2. Double-click it. The strip appears, and EdgeMon adds itself to your application menu.
3. Keep the file where it is. If you move it, double-click it once so the menu finds it again.

Press Ctrl+Alt+E on Linux, or Control+Option+E on a Mac, to hide or show the strip. Quit is in the strip's menu.

## First time on Bazzite

Run these one at a time in Konsole. Nothing is installed on Bazzite itself; the tools go in a distrobox.

```bash
distrobox create --yes --name edgemon --image registry.fedoraproject.org/fedora-toolbox:$(rpm -E %fedora)
```

```bash
distrobox enter edgemon -- sudo dnf install -y git gh
```

Sign in to GitHub (pick GitHub.com, HTTPS, "Yes", then "Login with a web browser"):

```bash
distrobox enter edgemon -- gh auth login
```

```bash
mkdir -p ~/projects && cd ~/projects && distrobox enter edgemon -- gh repo clone ItsJizzle/edgemon
```

```bash
cd ~/projects/edgemon && ./scripts/setup.sh
```

```bash
cd ~/projects/edgemon && ./scripts/build.sh
```

The build takes several minutes the first time and ends with `Built.`

## Working with Claude on Bazzite

Open the `~/projects/edgemon` folder in the Claude desktop app (the one in your Ubuntu distrobox) and start with:

```
Read CLAUDE.md and README.md, then help me test Phase 0.
```

The scripts notice they were started from another distrobox and run themselves on Bazzite. The first time, you may be asked to install a small helper called `host-spawn`; say yes.

## Run it

Start the strip and leave that terminal open (it shows messages):

```bash
cd ~/projects/edgemon && ./scripts/run.sh native
```

| Try | You should see |
|---|---|
| Start | A black strip with CPU, GPU, RAM, VRAM and Disk gauges, then network, fans, uptime and top processes |
| Menu > **Cards**, click a name | That card is hidden or shown again |
| Menu > **Cards**, click an arrow | That card moves one place earlier |
| Every card on, largest **Size** | Cards shrink if needed; none is cut off |
| Start | A clock card with the time and date |
| Menu > **Look** | A tile for each theme: Neon, Cyberpunk, Phosphor, Dracula, Amber VFD, Mono and Wallpaper. Click one to use it |
| The **Wallpaper** tile | The desktop's colour picker. Click a colour on your wallpaper and the strip takes it. **Main colour** and **End colour** change it later |
| Menu > **Cards** > **Music** (only if it is greyed out), then **Back** | A music card under the clock, or at the end if you have saved settings. With no player open it says "Nothing playing" |
| Play something in a browser, then in a music app | Title, artist and a picture where the player provides one. Spotify's cover art is downloaded from its picture server (`i.scdn.co`), the only place on the internet EdgeMon connects to |
| The three buttons on the music card | Previous, play or pause, next. A faded button is one the player does not offer |
| Compare with KDE System Monitor | Numbers close to each other |
| The three-bar button | **Cards**, **Dials**, **Look**, **Window** and **Quit** replace the cards; **Back** returns from a section |
| CPU and GPU dials | Temperature in the middle, load on the first line below |
| Click a dial card, or Menu > **Dials** > **CPU: temp** (or GPU, RAM, VRAM, Disk) | The dial steps to the next reading: temperature, load or used, clock speed, power |
| Press and hold a card for a moment, then drag it | It dips, then lifts with a glow while the others dim. It follows the pointer, the others slide out of its way, and it glides into place when you let go |
| Menu > **Graphs** > **CPU: dial** (or any other card listed) | That card becomes a line graph of the last minute, sliding left; press again for the dial |
| Menu > **Window** > **Move edge**, four times | Cards fit on all four edges, nothing cut off |
| Ctrl+Alt+E | The strip slides off its edge, then slides back. With another monitor beyond that edge it just disappears and reappears |
| Menu > **Window** > **Windows: beside**, then maximise a window | The window stops at the strip. Press it for **Windows: under** and the window goes underneath |
| Menu > **Window** > **Docked** | A normal window you can drag; press **Floating** to dock it again |
| Menu > **Window** > **Hide**, then run the command below | It comes back |
| Menu > **Quit**, then start again | It remembers edge and size |

```bash
cd ~/projects/edgemon && ./scripts/run.sh native --toggle
```

If the hotkey does not work, paste me the terminal messages. You can also bind that command yourself in System Settings > Keyboard > Shortcuts.

To print the readings in the terminal without opening the strip:

```bash
cd ~/projects/edgemon && ./scripts/run.sh native --sensors
```

## Layout

| Try | You should see |
|---|---|
| The three-bar button | Menu buttons fly in one by one and stack above it; the cross closes it |
| Menu > **Look** > **Next size**, five times | Five widths. The wider two put the dials in two columns |
| Menu > **Dials** > **Details: on** | Reads **Details: off**: just the dials, drawn larger. Press again for the extra readings |
| Show only a few cards on a wide strip | They grow to use the space |
| **Look** > the **Cyberpunk** tile | Cut corners, yellow tags and buttons, split-colour numbers |
| Watch it for a minute on the scaled screen | No flashing or black lines at the edges |

## Fan boost

EdgeMon switches between Modes you saved in CoolerControl; it never sets a fan speed itself.

1. Install CoolerControl: `ujust install-coolercontrol install`
2. In http://localhost:11987, save a Mode called `Standard` (everyday) and one called `Boost` (fans up).
3. Make an access token with **Write Access**, then run `~/projects/edgemon/scripts/save-token.sh` and paste it.
4. Restart EdgeMon. A **Boost** button appears at the end of the strip, above the menu button (three bars).

| Try | You should see |
|---|---|
| Press **Boost** | Fans speed up; the button counts down from 10:00 |
| Press it again | Fans settle; the Mode you were on before is back |
| Let it run out | The same, by itself |
| Press **Boost**, then **Menu** > **Quit** | The old Mode comes back as it closes |
| Press **Boost**, then force-close EdgeMon | The old Mode comes back when the 10 minutes are up |
| **Auto boost: off**, under Boost | Reads **Auto boost: on**: boosts by itself when the CPU or GPU reaches 80 °C, until both are 70 °C or lower |

To change the times and temperatures, edit `boost_minutes`, `fan_on` and `fan_off` in `~/.config/edgemon/native.json` while EdgeMon is closed. Set `fan_watch` to `"load"` to go by load instead.

## Your own themes

Copy a file from the `themes` folder into `~/.config/edgemon/themes/`, rename it, change its colours and restart EdgeMon. It joins the tiles under **Look**.

## Measure

With the strip showing, in a second terminal (takes 60 seconds):

```bash
cd ~/projects/edgemon && python3 scripts/measure.py native
```

Then hide the strip and measure again.

## On the Mac (early, on the `macos` branch)

So far: a docked strip with all the cards, the music card included, and all the themes. Needs Rust, installed with rustup.

```bash
cd ~/projects/edgemon && ./scripts/build.sh
```

```bash
cd ~/projects/edgemon && ./scripts/run.sh native
```

| Try | You should see |
|---|---|
| Start | A strip on the right edge, between the menu bar and the Dock: clock, CPU, GPU, RAM, disk, network, uptime and top processes. No Dock icon |
| Compare with Activity Monitor | Memory Used and the busiest programs close to each other |
| On a Mac with fans | A **Fans RPM** card with each fan's speed, 0 when a fan is stopped. EdgeMon only reads them |
| Three-bar button > **Cards**, click a name or an arrow | The card hides or shows, or moves one place earlier |
| Three-bar button > **Look** | A tile for each theme; click one to use it |
| Click the **Wallpaper** tile, then a colour on your wallpaper | A colour loupe; after the click the strip takes that colour. **Main colour** picks again, **End colour** sets where the dials' gradient ends |
| Click a dial | It steps to the next reading |
| Click the clock | It switches between 14:05 and 2:05 pm, and stays that way |
| Press and hold a card for a moment, then drag it | It dips, then lifts with a glow while the others dim. It follows the pointer, the others slide out of its way, and it glides into place when you let go |
| Three-bar button > **Graphs** > **CPU: dial** | The CPU card becomes a line graph of the last minute, sliding left. It takes a few seconds to draw the first line |
| Play something in Spotify or a browser | Title, artist and a picture on the music card |
| The three buttons on the music card | Previous, play or pause, next |
| Control+Option+E | The strip slides off its edge, then slides back |
| Three-bar button > **Window** > **Move edge**, four times | It visits all four edges |
| **Window** > **Docked** | A normal window you can drag; press **Floating** to dock it again |
| Switch to another desktop (Control+arrow) | The strip is there too |
| **Quit** | It closes |

### Keeping windows out from under the strip

A Mac cannot reserve screen space, so EdgeMon moves windows instead. That needs the Accessibility permission, which lets it read and control other apps' windows. Open the app itself, so macOS gives the permission to EdgeMon and not to your Terminal:

```bash
cd ~/projects/edgemon && ./scripts/package-mac.sh --app && open target/package/mac/dmg/EdgeMon.app
```

| Try | You should see |
|---|---|
| Three-bar button > **Window** > **Windows: under** | macOS asks about Accessibility. **Open System Settings**, then switch EdgeMon on. The button reads **Windows: no access** until you do, then **Windows: beside** |
| Maximise a window | It narrows to end at the strip, a moment later |
| Drag a window under the strip and let go | It jumps beside the strip |
| Control+Option+E | The strip leaves and windows it had moved go back; press again and they make room |
| Press **Windows: beside** | Back to **under**; windows stay where you put them |

macOS only keeps the permission across rebuilds if EdgeMon is signed with the same certificate each time. Make one of your own, once:

```bash
cd ~/projects/edgemon && ./scripts/signing-cert-mac.sh
```

Each build then asks for your Mac password to use it: click **Allow**, not **Always Allow**. If the switch is on in System Settings but the button says no access, remove EdgeMon there with **−** and add it again.

Full screen windows are left alone. Some apps will not go narrower than a certain width, and stay partly under.

Measure it with the strip showing (60 seconds):

```bash
cd ~/projects/edgemon && python3 scripts/measure.py native
```

## Not built yet

Drag to resize, tray icon, start at login, the fallback for desktops without edge docking (GNOME), Windows, and most of macOS.

## Getting a newer version

```bash
cd ~/projects/edgemon && distrobox enter edgemon -- git pull && ./scripts/build.sh
```
