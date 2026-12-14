# EdgeMon

A slim, edge-docked system monitor. So far: live CPU, GPU, RAM and video memory cards, for Linux (KDE).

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
| Start | A black strip with CPU, GPU, RAM and VRAM gauges updating every second |
| Compare with KDE System Monitor | Numbers close to each other |
| **Menu** | The buttons replace the cards; **Back** returns |
| CPU and GPU dials | Temperature in the middle, load on the first line below |
| Menu > **CPU: temp** or **GPU: temp**, then **Back** | That dial shows load instead; choose again to switch back |
| Menu > **Edge**, four times | Cards fit on all four edges, nothing cut off |
| Menu > **Size**, three times | Three thicknesses, nothing cut off |
| Ctrl+Alt+E | Strip hides, then comes back |
| Menu > **Space off**, then maximise a window | The window stops at the strip |
| Menu > **Pinned** | A normal window you can drag; press **Float** to re-dock |
| Menu > **Hide**, then run the command below | It comes back |
| Menu > **Quit**, then start again | It remembers edge and size |

```bash
cd ~/projects/edgemon && ./scripts/run.sh native --toggle
```

If the hotkey does not work, paste me the terminal messages. You can also bind that command yourself in System Settings > Keyboard > Shortcuts.

To print the readings in the terminal without opening the strip:

```bash
cd ~/projects/edgemon && ./scripts/run.sh native --sensors
```

## Measure

With the strip showing, in a second terminal (takes 60 seconds):

```bash
cd ~/projects/edgemon && python3 scripts/measure.py native
```

Then hide the strip and measure again.

## Not built yet

Drag to resize, tray icon, start at login, the fallback for desktops without edge docking (GNOME), and Windows and macOS.

## Getting a newer version

```bash
cd ~/projects/edgemon && distrobox enter edgemon -- git pull && ./scripts/build.sh
```
