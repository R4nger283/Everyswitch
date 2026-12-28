![Everyswitch with a fader for every program that makes sound](images/desk.webp)

Everyswitch is a free and open source program that controls your Windows computer from one window.

I wanted one place for everything: sound, screen, power, running programs, startup, services, disk, network, devices, and the settings Windows hides three menus deep. This is it.

### [Download for Windows](../../releases/latest/download/Everyswitch-setup.exe)

Windows will probably warn you about an "unknown publisher". Getting rid of that takes a paid certificate and I don't have one. Click "More info", then "Run anyway". You need 64-bit Windows 10 or 11. So far I've only tried it on Windows 11.

### Just type it

Press Ctrl+K and write what you want. "volume 30", "close chrome", "shut down in 45 min" and "dark theme off" all work. It understands Turkish too, so "ses 30" and "45 dk sonra kapat" do the same. In the settings you can turn on Ctrl+Alt+K, which opens this box from any program.

![Typing "shut down in 45 min" into the command box](images/command-box.webp)

### What's in it

It opens on a mixing desk. Every program that makes sound has its own fader, there's one for the brightness of your screen, and below them you see how busy the computer is. If you have a setup you like, say for gaming, save it as a scene and bring it back with one click.

The other pages:

- Display has brightness, contrast, resolution and refresh rate. If you don't confirm a new resolution within 15 seconds, the old one comes back.
- Power shuts down, restarts, sleeps or locks, now or later. The power plan is there too.
- Running programs lets you end them, freeze them, change their priority or cut them off from the internet.
- Installed programs opens, removes and updates them.
- Startup and Services show what runs without being asked, and let you change that.
- Disk cleans up and shows what takes up the space.
- Network has DNS, ping and a list of which programs are connected to what.
- Devices turns single devices off and on.
- Windows settings has the switches people look for most, like the taskbar, File Explorer, games and privacy.
- Command line runs PowerShell commands and remembers the ones you save.

![The Windows settings page](images/windows-settings.webp)

### Before you flip switches

These are the real switches of your computer. If you turn off a device, it's off. Everyswitch tells you when something belongs to Windows, and it refuses to end the few processes Windows can't live without.

You can undo most changes on the History page. It can't bring back a program you removed or files you cleaned up. And if you cut a program off from the internet, undo that before you uninstall Everyswitch, because the firewall rule stays.

Everyswitch runs with your normal rights. Changes that need an administrator have a small shield next to them, and Windows asks you first.

### Going online

There's no account and nothing about you is collected. The Network page pings your router and 1.1.1.1 while it's open, and updates come through winget, Microsoft's package manager. The window itself is drawn by Microsoft's WebView2, which may contact Microsoft on its own.

### What doesn't work yet

Brightness and contrast only work on monitors that programs can talk to (DDC/CI). The built-in screen of a laptop doesn't work yet.

This is the first version, so something will break. When it does, [tell me here](../../issues).

### Supported languages

- English
- Turkish

You can switch between them on the Settings page.

### Building it yourself

The source code is here under the MIT license. You need [Rust](https://rustup.rs) and the C++ build tools that come with Visual Studio.

```
cargo run -p everyswitch
```

The tests are `cargo test`. With [Node](https://nodejs.org) you can also run `node tools/ui-test.mjs`, which opens the window next to your screen and clicks through it.

For the setup file, run `cargo install tauri-cli` once and then `node tools/release.mjs`.
