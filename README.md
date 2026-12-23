# <img src="assets/icon.png" width="40" alt=""> EdgeMon

**A lightweight system monitor that lives on the edge of your screen and barely touches what it is measuring.** Temperatures, load, memory, network and what's playing, in a slim strip you can theme, rearrange or tuck away with one key.

For the Mac (Apple chips), Windows (10 and 11, Intel/AMD and ARM) and Linux (KDE Plasma on Wayland).

**Windows is new.** It passes its tests on GitHub's test machines but has not yet been tried on a real PC. If something is wrong, [send a problem report](#if-something-is-wrong-on-windows).

## Light on your computer

| On a MacBook Air M5 | Processor | Memory |
|---|---|---|
| Hidden | **0.00 %** | 28 MB |
| Showing dials, in everyday use | **0.12 %** | 55 MB |
| Showing three live graphs over theme artwork | **0.92 %** | 31 MB |

| On a Linux desktop (Bazzite, KDE Plasma) | Processor | Memory |
|---|---|---|
| Hidden | **0.00 %** | 21 MB |
| Showing two live graphs, CPU and GPU | **0.19 %** | 22 MB |

| On Windows (GitHub's 4-core virtual test machines, x64 and ARM) | Processor | Memory |
|---|---|---|
| Hidden | **0.00 %** | 25 MB |
| Showing dials | **under 0.3 %** | 33 MB |
| Showing three live graphs | **about 1 %** | 33 MB |

- **A native app,** written in Rust. No browser engine or web view inside, and a download of a few megabytes.
- **Does little on purpose:** it reads the sensors once a second, redraws only for what moves, and stops drawing when hidden.
- **Graphs are the main cost on a Mac.** With dials only, it hardly registers.

<sub>60-second averages, as a share of the whole processor, counting the music helper. The busiest-programs card adds about 0.1 %, and an open Themes page with a moving graph can reach about 1.5 %. The busiest-programs and Themes figures are from the Mac. Windows has only been measured on virtual machines, which have no graphics card.</sub>

<p align="center">
  <img src="docs/media/hero.png" width="340" alt="EdgeMon on the right edge of a screen, with its Cards menu open">
  <img src="docs/media/menu.gif" width="340" alt="The menu buttons flying in, the Themes page opening and two themes being tried">
</p>

## What it does

- **Live cards:** clock, music, CPU, GPU, memory, graphics memory, disk, network, fans, uptime and the busiest programs. Show the ones you want, in the order you want.
- **Dials or graphs:** click a dial to step through temperature, load, clock speed and power, or turn it into a line graph of the last minute.
- **Music controls:** title, artist, cover art and previous, play/pause, next.
- **App switcher (Mac):** a button for each running app, to bring it forward without the Dock.
- **22 themes:** ten with artwork behind the cards, six light and dark ones to sit beside your code editor, plus one made from your wallpaper's colours.
- **Any edge, five sizes:** left, right, top or bottom, or floating as a normal window.
- **Out of your way:** hide and show it with a key, start it when you log in, and keep other windows from sliding underneath. On the Mac it can instead hide by itself while a window covers it. On Windows it also steps aside for full-screen games and videos.
- **Start or centre:** cards begin at one end of the strip, or sit in the middle of it.
- **Fan control (Linux):** switch between the Modes you have saved in CoolerControl, and boost the fans by hand or automatically when things get hot. The Mac and Windows show fan speeds but never change them.

<p align="center">
  <img src="docs/media/top.png" alt="EdgeMon along the top of a screen">
</p>

## See it work

### Arrange it your way

<table>
  <tr>
    <td align="center" width="33%"><img src="docs/media/drag.gif" width="200" alt="A card being held, lifted and dragged to a new place while the others slide out of its way"><br><b>Press and hold</b>, then drag a card</td>
    <td align="center" width="33%"><img src="docs/media/clicks.gif" width="200" alt="A dial clicked through its readings, the clock switched to 12-hour and the music paused"><br><b>Click</b> a dial, the clock or the player</td>
    <td align="center" width="33%"><img src="docs/media/boost.gif" width="200" alt="The fan Mode button stepping through three Modes, then Boost pressed and counting down"><br><b>Fan Modes and boost</b> (Linux)</td>
  </tr>
</table>

### Switch apps (Mac)

<p align="center">
  <img src="docs/media/switcher.gif" width="200" alt="App buttons on the strip being clicked, the ring moving to the app in front">
</p>

Switch on **App switcher** under **Cards**. It lists the apps the Dock would, which helps if you keep your Dock hidden. A click works like clicking the Dock icon: the app comes forward on whichever screen it is already on. EdgeMon does not move it to another screen. (The icons here are made up.)

### In the middle

<p align="center">
  <img src="docs/media/centre.gif" width="360" alt="Centre the cards being switched on and off, the cards moving to the middle of the strip and back">
</p>

### Busy or clean

<p align="center">
  <img src="docs/media/views.gif" width="472" alt="A full strip with graphs and lists being trimmed down to a clock and three dials from the Cards menu">
</p>

### Any edge

<p align="center">
  <img src="docs/media/edges.gif" alt="The strip moving to the bottom, left, top and right of a screen">
</p>

### Any size, gone in a keystroke

<p align="center">
  <img src="docs/media/sizes.gif" width="460" alt="The strip stepping through its five sizes">
  <img src="docs/media/hide.gif" width="360" alt="The strip sliding off the screen and back with a key">
</p>

### Keeps out of your way

<p align="center">
  <img src="docs/media/windows.gif" alt="A drawing of a window narrowing to make room for the strip, and widening again while the strip is hidden">
  <br><sub>Other windows move out from under the strip, and back when you hide it. (The window here is a drawing.)</sub>
</p>

### Or hides by itself (Mac)

<p align="center">
  <img src="docs/media/autohide.gif" width="480" alt="A drawing of a window covering the strip, which slides away, comes back when the pointer touches the edge and returns for good when the window shrinks">
  <br><sub>With <b>Auto-hide when covered</b>, the strip leaves while a window is over its place. Touch that edge of the screen to bring it back. It needs no permission. (The window here is a drawing.)</sub>
</p>

### Settings and wallpaper colours

<p align="center">
  <img src="docs/media/settings.gif" width="360" alt="Start at log in being switched on and the show and hide key being changed">
  <img src="docs/media/wallpaper.gif" width="480" alt="Colours being picked from a wallpaper and the strip taking them on">
  <br><sub>Start at log in and choose your own key, or pick colours off your wallpaper with a click (the picker is not shown).</sub>
</p>

## Themes

<p align="center">
  <img src="docs/media/themes.png" alt="Sixteen themes side by side">
</p>

### To match your editor

Catppuccin, JetBrains and Everforest, each dark and light ([where the colours come from](themes/CREDITS.md)).

<p align="center">
  <img src="docs/media/editors.png" width="760" alt="Catppuccin Mocha and Latte, JetBrains Dark and Light, Everforest Dark and Light side by side">
</p>

<p align="center">
  <img src="docs/media/live.gif" width="368" alt="Three themes with their graphs moving">
</p>

## Install

Get the file for your computer from the [latest release](https://github.com/ItsJizzle/edgemon/releases/latest).

| Your computer | File |
|---|---|
| Windows 10 or 11 | [EdgeMon-Setup.exe](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon-Setup.exe) |
| Mac with an Apple chip | [EdgeMon.dmg](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon.dmg) |
| Linux, KDE Plasma on Wayland | [EdgeMon-x86_64.AppImage](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon-x86_64.AppImage) |

### Windows

1. Run `EdgeMon-Setup.exe`. Windows shows **Windows protected your PC**: click **More info**, then **Run anyway**.
2. Click through the installer. It installs for you only and does not ask for administrator rights.
3. The strip appears on the right edge. There is no taskbar button or tray icon: if it is hidden, press **Ctrl + Alt + E** or open EdgeMon again from the Start menu. To quit, use **☰ > Settings > Quit EdgeMon**.

The one installer covers both Intel/AMD and ARM computers. To run it without installing, take [EdgeMon-windows-x64.exe](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon-windows-x64.exe) or [EdgeMon-windows-arm64.exe](https://github.com/ItsJizzle/edgemon/releases/latest/download/EdgeMon-windows-arm64.exe) and double-click it.

#### CPU temperature and motherboard fans

Windows does not tell ordinary programs how hot the processor is or how fast the fans turn. Everything else works without this.

To add them, run [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases), a free program that can read them:

1. Unzip it and run `LibreHardwareMonitor.exe`. It asks for administrator rights. It then asks whether to install the **PawnIO** driver: click **OK**, as that is what reads the processor.
2. Choose **Options > Remote Web Server > Run**.
3. Under **Options**, tick **Run On Windows Startup**, **Start Minimized** and **Minimize To Tray**, so it is always there.

EdgeMon reads it from your own computer (`127.0.0.1`, port 8085) within about 20 seconds. Keep the port at 8085. EdgeMon needs nothing opened in the firewall, so leave other computers unable to reach it.

ARM laptops report some temperatures to Windows itself, so EdgeMon may show them with nothing extra installed. Graphics card temperature, load and fan need nothing extra.

### Mac

1. Open `EdgeMon.dmg` and drag EdgeMon onto **Applications**.
2. Open EdgeMon. macOS blocks it the first time.
3. Open **System Settings > Privacy & Security**, scroll down and click **Open Anyway**.
4. The strip appears on the right edge. There is no Dock icon.

If a second warning names `media.dylib`, allow it in the same place, then quit EdgeMon and open it again.

### Linux

If you already run EdgeMon from the source folder, quit that first, or opening the download just brings up the old one.

1. Right-click the downloaded file > **Properties > Permissions**, and tick the box that lets it run as a program.
2. Double-click it. The strip appears, and EdgeMon adds itself to your application menu.
3. Keep the file where it is. If you move it, double-click it once so the menu finds it again.

## Using it

Press **☰** on the strip to open the menu, then pick a page.

| Page | What is there |
|---|---|
| **Cards** | Switch cards on or off, move them up or down, choose what each dial reads and whether it is a dial or a graph |
| **Themes** | Every theme. **Wallpaper** lets you pick one or two colours off your desktop |
| **Position** | Screen edge, docked or floating, size, centred cards, which monitor, keeping windows clear or auto-hide, and hiding the strip |
| **Settings** | Start when you log in, the show/hide key, 12 or 24-hour clock, fan Mode and auto boost (Linux), quit |

On the strip itself:

- **Click a dial** to change its reading, or **click the clock** to switch 12 and 24-hour.
- **Press and hold a card,** then drag it to a new place.
- **Control + Option + E** (Mac) or **Ctrl + Alt + E** (Windows and Linux) hides and shows it. Change the key under **Settings**. On some European keyboards Ctrl + Alt + E also types **€**: pick another key if you need that.

## Fan control on Linux

This is optional, and Linux only. The Mac and Windows show fan speeds but never control them.

EdgeMon does not set fan speeds itself. [CoolerControl](https://gitlab.com/coolercontrol/coolercontrol) owns the fans, and you set it up separately. EdgeMon lists the **Modes** you save there and switches between them.

A Mode is a saved set of what every fan and pump is doing. A CoolerControl *Profile* is one fan curve; to switch between sets of curves, give your fans the profiles you want and save that as a Mode. A Mode points at its profiles rather than copying them, so editing a profile changes every Mode that uses it.

<p align="center">
  <img src="docs/media/modes.gif" width="520" alt="Settings opened and fan Modes picked from the list, the strip's Mode button changing to match">
</p>

Already set up for the Boost button? There is nothing to redo: all your Modes appear by themselves.

1. Install CoolerControl. On Bazzite:

   ```bash
   ujust install-coolercontrol
   ```

   Other systems: see [CoolerControl's install guides](https://docs.coolercontrol.org).

2. Open http://localhost:11987 in your browser and sign in as `CCAdmin`. The first time, it has you change the password.
3. Set your fans the way you want them day to day. Then go to **Cooling > Modes** and create a Mode from the current settings. Name it as you like.
4. Do the same for each other setup you want, such as quiet or gaming: change the fans, then create another Mode. To change one later, set the fans and update that Mode from the current settings.
5. For the Boost button, turn the fans up and create one more Mode named `Boost`. Skip this if you only want to switch Modes.
6. In the **Access** menu, choose **Access Tokens**, then **Create Token**. Give it a name, switch **Write Access** on, leave the expiry date empty and click **Create**. Copy the token now: it is only shown once.
7. Run this, paste the token and press Enter. It is not shown, and only your user can read the saved file.

   ```bash
   mkdir -p ~/.config/edgemon && (umask 077; read -rsp "Paste the token, then press Enter: " t && printf '%s\n' "$t" > ~/.config/edgemon/coolercontrol-token) && echo Saved
   ```

8. Quit EdgeMon and open it again. A **FANS** button showing the current Mode appears next to **☰**.

**The Mode button** switches to your next Mode. **Settings > Fan Mode** lists them all, to pick one directly. Picking `Boost` from that list leaves it on until you pick another. Modes you add or change in CoolerControl show up within a few seconds. It reads **Custom** when you have changed fans by hand in CoolerControl and no Mode is on.

**Boost** runs the `Boost` Mode for 10 minutes; press it again to stop early. **Settings > Boost by itself when hot** starts it when the CPU or GPU reaches 80 °C and ends it once both are 70 °C or lower. When a boost ends, or you quit EdgeMon during one, the Mode you were on before comes back. If EdgeMon crashes, it comes back once the boost's time is up. Picking a Mode yourself, here or in CoolerControl, ends the boost, and the automatic boost waits until things have cooled.

To switch Modes from the keyboard, add a command in **System Settings > Keyboard > Shortcuts** that runs the AppImage with `--next-fan-mode` on the end.

Motherboard fan speeds missing? On some boards this loads the driver until the next restart:

```bash
sudo modprobe nct6775
```

If that brings them back, this loads it at every start:

```bash
echo nct6775 | sudo tee /etc/modules-load.d/nct6775.conf
```

Your board may use a different driver, and CoolerControl in a container may need extra setup to see it: check [CoolerControl's driver guide](https://docs.coolercontrol.org/devices/kernel-modules).

## If something is wrong on Windows

Choose **EdgeMon problem report** in the Start menu, or **Save a problem report** at the bottom of **☰ > Settings**. After a few seconds, `EdgeMon-report.txt` opens from your desktop. It lists your version of Windows, your screens and graphics card, the readings EdgeMon can and cannot get, your EdgeMon settings and its recent messages. It holds no song titles or file names of yours, and nothing is sent anywhere: you choose whether to pass it on.

## Permissions and prompts

Everything EdgeMon can ask you for, why, and what happens if you say no.

### Mac

| You see | When | What it is for | Why it is needed | If you refuse |
|---|---|---|---|---|
| "Apple could not verify…", cleared with **Open Anyway** (it may ask for your login password) | The first time you open a downloaded copy, possibly again after an update | Letting EdgeMon run at all | EdgeMon is not notarised by Apple, which needs a paid developer account | EdgeMon does not open |
| The same warning naming `media.dylib` | The first run with the music card on | Showing what is playing, and the player buttons | macOS tells only Apple's own programs what is playing, so a part of macOS loads EdgeMon's small helper | No music card |
| **System & App Protection Override** (macOS 27.3 and later) or **Accessibility** (earlier) | Only when you switch on **Position > Move windows out of the way** | Moving or narrowing other apps' windows so they are not under the strip | A Mac cannot reserve screen space, and only this permission lets an app move another app's window. From macOS 27.3 it is broad: it lets an app see and control other apps | The strip sits on top of windows; everything else works |
| A **Background Items Added** notice (nothing to approve) | When you switch on **Settings > Start when you log in** | Opening EdgeMon when you log in | macOS announces every new login item | Remove it in System Settings and EdgeMon no longer starts by itself |

If you would rather not grant it, switch on **Position > Auto-hide when covered** instead. It needs no permission: the strip slides away while a window covers its place, and comes back when the window moves or you touch that edge of the screen.

On macOS 27.3 or later, allow window moving in **System Settings > Privacy & Security > System & App Protection Override** by choosing **Override System Protections** for EdgeMon. The Accessibility list there is now only for tools such as screen readers.

If **Move windows out of the way** stops working after an update, remove EdgeMon from that list with **−**, then switch it on again.

### Windows

| You see | When | What it is for | Why it is needed | If you refuse |
|---|---|---|---|---|
| **Windows protected your PC**, cleared with **More info > Run anyway** | The first time you run a downloaded copy, possibly again after an update | Letting EdgeMon run at all | EdgeMon is not signed with a paid certificate, so Windows does not know it | EdgeMon does not run |
| LibreHardwareMonitor asking for administrator rights, and to install the PawnIO driver | Only if you want CPU temperature and motherboard fans | Reading the processor's and motherboard's sensors | Windows keeps these from ordinary programs | No CPU temperature or motherboard fans; everything else works |

### Linux

| You see | When | What it is for | Why it is needed | If you refuse |
|---|---|---|---|---|
| The **run as a program** tick box (a step, not a prompt) | Once for each download | Letting the file run | Linux does not run downloaded files until you say so | EdgeMon does not open |
| Your desktop asking about a keyboard shortcut | It may appear the first time EdgeMon starts | The show/hide key | Wayland does not let an app take keys by itself; the desktop grants them | No key; use the menu, or set your own shortcut as below |
| A CoolerControl **access token with Write Access** (you create it) | Only if you want fan control | Switching between your saved Modes | Changing a Mode is a change, so read access is not enough | No fan buttons; fan speeds still show |
| Your password, from `ujust` | Only if it asks while installing CoolerControl | Installing CoolerControl | It is a system service | No fan control |

To set the shortcut yourself, add a command in **System Settings > Keyboard > Shortcuts** that runs the AppImage with `--toggle` on the end.

### Not asked for

- **No administrator or root access** to run EdgeMon on any system.
- **No Screen Recording** permission: on the Mac and Linux the wallpaper colour picker is the system's own, and EdgeMon gets only the colour you click. Windows has no picker to borrow, so there EdgeMon reads the one point you click.
- **No Input Monitoring** for the Mac key.
- **Nothing at all** for the Mac's auto-hide and app switcher.

## Privacy

EdgeMon has no accounts, no telemetry and no update check. Readings and settings stay on your computer. It goes online for one thing only: on Linux, fetching Spotify's cover art from Spotify's picture server (`i.scdn.co`). Fan control talks to CoolerControl, and Windows temperatures come from LibreHardwareMonitor, both on your own computer.

## Updating and removing

**Update:** on Windows, run the new `EdgeMon-Setup.exe`. On the Mac and Linux, quit EdgeMon, then replace the app (Mac) or the file (Linux) with the new download. Your settings are kept.

**Remove:**

On Windows, remove EdgeMon under **Settings > Apps > Installed apps**. To forget your settings too, delete the folder `%APPDATA%\edgemon`.

On the Mac and Linux:

1. Switch off **Settings > Start when you log in**, then quit.
2. Mac: move EdgeMon from Applications to the Bin. Linux: delete the AppImage, `~/.local/share/applications/app.edgemon.Native.desktop` and `~/.local/share/icons/hicolor/512x512/apps/app.edgemon.Native.png`.
3. To forget your settings too, delete the folder `~/.config/edgemon`.

## Make your own theme

Copy a file from [`themes`](themes) into `~/.config/edgemon/themes/` (Windows: `%APPDATA%\edgemon\themes\`), rename it, change its colours and restart EdgeMon. It joins the others on the **Themes** page.

## Building from source

See [DEVELOPING.md](DEVELOPING.md).

## Licence

[MIT](LICENSE). The copy of `softbuffer` in [`vendor`](vendor) keeps its own licence.

---

The pictures on this page are drawn by EdgeMon's own code on a Mac, with made-up readings and a made-up song.
