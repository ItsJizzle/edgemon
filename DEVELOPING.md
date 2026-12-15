# Building and testing EdgeMon

For using EdgeMon, see [README.md](README.md). This is for working on it.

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

To get a newer version later:

```bash
cd ~/projects/edgemon && distrobox enter edgemon -- git pull
```

## Build and run (Linux and Mac)

A Mac needs Rust, installed with rustup, and the Xcode tools.

```bash
cd ~/projects/edgemon && ./scripts/build.sh
```

The first build takes several minutes and ends with `Built.`

```bash
cd ~/projects/edgemon && ./scripts/run.sh native
```

If you also use the downloaded app, quit it first, or this just wakes that one up.

| Option | What it does |
|---|---|
| `--toggle`, `--show`, `--hide`, `--quit` | Controls the running copy |
| `--menu`, `--page cards` | Opens or closes the menu, or opens a page (`cards`, `themes`, `position`, `settings`) |
| `--sensors` | Prints the readings without opening the strip |
| `--mock` | Made-up readings |

On Bazzite, the scripts notice if they were started from another distrobox and run themselves on the host. The first time, you may be asked to install a small helper called `host-spawn`.

## What to check

| Try | You should see |
|---|---|
| **☰** | Cards, Themes, Position and Settings fly in and stack; the cross closes them |
| Each of those buttons | Its page opens beside it, as tall as its contents, nothing cut off |
| **Position**, each edge and size | The strip moves and everything still fits |
| **Themes**, each tile | The strip and the page take the theme |
| Press and hold a card, then drag | The others slide out of the way |
| The show/hide key | The strip slides off its edge and back |
| **Settings > Change** under Show or hide key | Mac: press the new keys. Linux: the system's shortcut settings |
| **Settings > Start when you log in**, then log out and in | EdgeMon starts by itself |
| Play something | Title, artist, art and working buttons |
| Linux: **Boost**, then quit EdgeMon | The fans go up, then the old Mode returns |
| Linux: the Mode button under **FANS** | Each press goes to your next Mode, leaving out Boost; CoolerControl shows the same one on |
| Linux: **Settings > Fan Mode** | Every Mode you saved, the current one ringed; picking one switches |
| Linux: save a new Mode in CoolerControl | It appears in that list within a few seconds |
| Linux: **Boost**, then pick a Mode | The countdown stops and your pick stays |

## Mac app and signing

```bash
cd ~/projects/edgemon && ./scripts/package-mac.sh --app && open target/package/mac/dmg/EdgeMon.app
```

macOS keeps the Accessibility permission across rebuilds only if the app is signed with the same certificate each time. Make one of your own, once:

```bash
cd ~/projects/edgemon && ./scripts/signing-cert-mac.sh
```

Each build then asks for your Mac password to use it: click **Allow**, not **Always Allow**.

## Releasing

Push a `v*` tag: GitHub builds the AppImage and makes a draft release. Make the dmg here with `./scripts/package-mac.sh`, upload it to the draft, then publish.

## Pictures for the GitHub page

Needs ImageMagick. Draws into `docs/media` from the app's own code with made-up readings:

```bash
cd ~/projects/edgemon && python3 scripts/showcase.py
```

## Measure

With the strip showing, in a second terminal (takes 60 seconds), then again with it hidden:

```bash
cd ~/projects/edgemon && python3 scripts/measure.py native
```
