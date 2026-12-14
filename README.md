# EdgeMon

A slim, edge-docked system monitor. So far: an empty strip with one CPU gauge, for Linux (KDE).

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
| Start | A black strip on the right edge; the gauge updates every second |
| First start | A KDE box asking about a shortcut. Accept it |
| Ctrl+Alt+E | Strip hides, then comes back |
| **Edge** | It moves round all four edges |
| **Space off**, then maximise a window | The window stops at the strip instead of going under it |
| **Pinned** | It becomes a normal window you can drag. Press again to re-dock |
| **Size** | Three thicknesses |
| **Screen** | Moves to the next monitor (does nothing with one monitor) |
| **Hide**, then run the command below | It comes back |
| **Quit**, then start again | It remembers edge and size |

```bash
cd ~/projects/edgemon && ./scripts/run.sh native --toggle
```

If the hotkey does not work, paste me the terminal messages. You can also bind that command yourself in System Settings > Keyboard > Shortcuts.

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
