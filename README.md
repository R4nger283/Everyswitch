![Everyswitch](images/cover.png)

Everyswitch is a free and open source program that controls your whole computer from one window. It's for Windows and Linux.

I wanted one place for everything: sound, screen, power, running programs, startup, services, disk, network, devices, and the settings that hide three menus deep. So I'm making it. There's a [small website](https://r4nger283.github.io/Everyswitch/) too.

![The mixing desk, with a fader for every program that makes sound](images/desk.webp)

### [Download for Windows](../../releases/latest/download/Everyswitch-setup.exe)

Windows will probably warn you about an "unknown publisher". Getting rid of that takes a paid certificate and I don't have one. Click "More info", then "Run anyway". You need 64-bit Windows 10 or 11. So far it has only been tried on Windows 11.

### [Download for Linux (.deb)](../../releases/latest/download/Everyswitch-amd64.deb)

The Linux version is new, so treat it as a trial. It's for Ubuntu 22.04 or newer and Debian 12 or newer. It has been tried on Ubuntu 24.04 with GNOME and on Ubuntu 26.04 with KDE Plasma, both in a virtual machine, but not on a real Linux computer yet. The page with the system settings only knows GNOME, KDE Plasma and Cinnamon.

### Just type it

Press Ctrl+K and write what you want. "volume 30", "close chrome", "shut down in 45 min" and "dark theme off" all work. It also understands the language you use the program in. In Turkish that would be "ses 30", in German "in 45 Minuten herunterfahren". In the settings you can turn on Ctrl+Alt+K, which opens this box from any program. You can pick more keys there, for example to mute your microphone during a game.

![Typing "shut down in 45 min" into the command box](images/command-box.webp)

### What's in it

It opens on a mixing desk. Every program that makes sound has its own fader, there's one for the brightness of your screen, and below them you see how busy the computer is. If you have a setup you like, say for gaming, save it as a scene and bring it back with one click. A scene can also come by itself, while a game is running or every night at 11. When that's over, everything goes back to how it was.

The other pages:

- Display has brightness, contrast, resolution and refresh rate. If you don't confirm a new resolution within 15 seconds, the old one comes back.
- Power shuts down, restarts, sleeps or locks, now or later. The power plan is there too.
- Optimizer checks what slows the computer down.
- Debloat removes what came with Windows and nobody asked for.
- Running programs lets you end them, freeze them or change their priority. On Windows you can also cut them off from the internet.
- Installed programs opens, removes and updates them.
- Startup and Services show what runs without being asked, and let you change that.
- Disk cleans up and shows what takes up the space.
- Network has DNS, ping and a list of which programs are connected to what.
- Devices turns single devices off and on.
- System settings has the switches people look for most, like the taskbar, files, the mouse and privacy.
- Command line runs commands and remembers the ones you save.

### Optimizer

This page measures a few things and tells you what it found. Maybe your monitor runs at 60 Hz and could do 144, or the power plan holds the processor back. Nothing changes until you press a button, and if everything is fine it says so.

![The optimizer page with things that could be better and things that are fine](images/optimizer.webp)

### Debloat

This one is only there on Windows. It lists the apps that came with your computer and ticks the ones hardly anybody misses. You decide which ones go. On the second tab you can turn off ads, suggestions and tracking, one by one or all at once. It can make a Windows restore point before it starts.

If you want an app back, the History page can bring it back, as long as Microsoft still offers it. What you had saved in the app is gone, though.

![The debloat page with a list of apps to remove](images/debloat.webp)

### Before you flip switches

These are the real switches of your computer. If you turn off a device, it's off. Everyswitch tells you when something belongs to the system, and it refuses to end the few processes your computer can't live without.

You can undo most changes on the History page. It can't bring back files you cleaned up or a normal program you removed. And if you cut a program off from the internet, undo that before you uninstall Everyswitch, because the firewall rule stays.

Everyswitch runs with your normal rights. Changes that need an administrator have a small shield next to them, and your computer asks you first.

### Going online

There's no account and nothing about you is collected. Once a day Everyswitch asks GitHub whether there's a newer version. It installs one only when you press the button, and you can turn the asking off in the settings. The Network page pings your router and 1.1.1.1 while it's open. When you look for updates, Everyswitch asks the package manager of your system, which is winget on Windows. The window itself is drawn by Microsoft's WebView2 there, and that may contact Microsoft on its own.

### What doesn't work yet

Brightness and contrast only work on monitors that programs can talk to (DDC/CI). On Windows, the built-in screen of a laptop doesn't work yet.

Everyswitch is still new, so something will break. When it does, [tell me here](../../issues).

### Supported languages

English, Arabic, Chinese (simplified and traditional), Czech, Dutch, French, German, Greek, Hindi, Hungarian, Indonesian, Italian, Japanese, Korean, Polish, Portuguese (Brazil), Romanian, Russian, Spanish, Swedish, Turkish, Ukrainian and Vietnamese.

Everyswitch starts in the language of your computer, and you can change it on the Settings page. Most of the translations haven't been read by a native speaker yet. If something sounds wrong in yours, [tell me](../../issues).

### Building it yourself

The source code is here under the MIT license. You need [Rust](https://rustup.rs) and the C++ build tools that come with Visual Studio. On Linux you need [these packages](https://v2.tauri.app/start/prerequisites/#linux) and `libpulse-dev` instead of Visual Studio.

```
cargo run -p everyswitch
```

The tests are `cargo test`. With [Node](https://nodejs.org) you can also run `node tools/ui-test.mjs`, which opens the window next to your screen and clicks through it.

`node tools/release.mjs` builds the setup file, or the .deb on Linux. On Windows it needs `cargo install tauri-cli` once.
