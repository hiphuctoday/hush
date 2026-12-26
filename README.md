# Hush

Press **F8** to mute Valorant. Press it again to unmute. Other apps, such as Discord, keep their sound.

Valorant's in-game voice chat is muted too, because it comes from the same app.

## Download

Get **Hush-Setup** from the
[latest release](https://github.com/hiphuctoday/hush/releases/latest).
It needs 64-bit Windows 10 or 11, and no administrator rights.

The installer isn't code-signed, so Windows may say it "protected your PC". To
continue, click **More info**, then **Run anyway**. You can compare the file
with the SHA-256 checksum published next to it.

## Use

Hush has no main window, only an icon in the taskbar tray: green when Valorant has sound, red when it is muted.

Click the icon to:

- mute or unmute
- change the hotkey
- start Hush with Windows
- check for updates
- quit (this also unmutes Valorant if Hush muted it)

While Hush runs, other programs don't receive the hotkey, so pick a key you don't use in game. The key is saved in `%APPDATA%\Hush\config.txt`.

## Updates

Once a day, Hush asks GitHub whether there is a new version, and tells you if so. It waits while Valorant is open. It only updates when you choose **Update to version ...** in its menu; Hush then restarts, which unmutes Valorant. To stop the daily check, turn off **Check automatically** in the menu.

Version 0.1.0 can't update itself. Download the newer installer once by hand.

## Is it allowed by Riot?

Riot has not approved Hush, so use it at your own risk. The risk looks low, but it isn't zero.

- Riot's [third-party app page](https://support.riotgames.com/en-us/valorant/account/third-party-applications) objects to apps that harm competitive integrity, such as those that reveal hidden information or play for you. Hush does neither.
- The [Terms of Service](https://www.riotgames.com/en/terms-of-service) (section 7.1) also ban unauthorized third-party programs that interact with Riot's services "in any way". That wording is very broad.

To be certain, ask Riot Player Support.

Hush uses the same per-app mute as the Windows volume mixer. It does not open the game's process, read its memory, draw over it, send input, use a keyboard hook, or need administrator rights. It uses the network only to check GitHub for updates and download them. Please keep it that way when changing the code.

## Troubleshooting

- **Valorant is silent when it starts.** It was closed while muted, and Windows remembered that. Press the hotkey once the game is playing sound.
- **The key does nothing in game.** Try another key, then try Windowed Fullscreen in Valorant's video settings.
- **"Used by another program".** Another app has that key. Pick a different one.

## Build

Needs [Rust](https://rustup.rs) 1.88 or newer.

```
cargo build --release              # creates target\release\hush.exe
cargo test
cargo test mutes_only -- --ignored # plays a very quiet tone on this PC
```

To publish a release, set the version in `Cargo.toml`, commit, and push a tag
such as `v0.1.0`. GitHub Actions then builds the installer and publishes it.

## License

[MIT](LICENSE). The libraries it uses have their own licenses, listed in
`THIRD-PARTY-LICENSES.html` next to the installed app.
