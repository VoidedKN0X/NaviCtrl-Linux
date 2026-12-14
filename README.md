# NaviCtrl for Linux phones

A native GTK4/libadwaita version of [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl), the full
music player for your self-hosted [Navidrome](https://www.navidrome.org/) server, for Linux phones
(postmarketOS/Alpine, Phosh). Written in Rust against Navidrome's Subsonic and own APIs, with the
Ctrl Tonal look of the Android app, and GStreamer as the player. No Android runtime, no emulation,
no web view.

Part of the Ctrl series by VKNXWorks.

## Install on your phone (postmarketOS / Alpine, aarch64)

Download `NaviCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/NaviCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring gst-plugins-base gst-plugins-good gst-libav
tar xzf NaviCtrl-Linux-*-aarch64-alpine.tar.gz && cd NaviCtrl-Linux-*-aarch64-alpine
sh install.sh
```

NaviCtrl installs into your own `~/.local` (no root needed). Your server password is kept
encrypted with a key in the keyring (gnome-keyring), so it needs to be running, as it is on Phosh.
Everything listed is already part of a postmarketOS Phosh install.

## Features

Everything NaviCtrl for Android does, on a Linux phone:

- **Songs tab** with your whole library, A to Z or Z to A by title, artist or album, or by date
  added, that opens instantly: songs are fetched a page at a time as they scroll into view, a bubble
  shows the letter (or month) while you scroll, and pulling down at the top refreshes. **Shuffle
  all** plays an endless random queue; **Play** plays the list in its order, topping the queue up as
  it goes. **Downloaded only** shows the songs saved on the phone.
- **Favourites tab** for songs, albums and artists.
- **Playlists tab** with your playlists and the ones shared on your server: play, shuffle, play
  next, add to the queue or download them, make new ones, rename or delete your own, and remove
  songs (smart and other people's playlists stay read-only).
- **Search** for songs, albums and artists as you type.
- **Album and artist pages**: artwork, details, favourite, download all, Play and Shuffle, discs,
  the artist's popular songs, albums, similar artists and biography.
- **Song menus** everywhere (tap ⋮ or long-press): play next, add to queue, start a mix of similar
  songs, add to playlist, favourite, download or remove the download, share a link, go to the album
  or artist. Albums and playlists have their own menus.
- **Now playing** with large artwork, seek bar, shuffle, repeat (all or one), favourite, the
  **Up next** queue (tap to jump, drag the handle to reorder, × to remove, clear what's after this
  song), **synced lyrics** that follow the song (tap a line to jump there) and the **sleep timer**
  (5 to 90 minutes, or at the end of this song). On wide screens, Up next and lyrics sit beside the
  player. The mini player floats above the tab bar.
- **Background playback** with controls on Phosh's lock screen, in quick settings and on Bluetooth
  headsets (MPRIS). Closing the window keeps the music playing.
- **Lyrics** from your server (OpenSubsonic structured lyrics or LRC), or, when it has none, from
  [LRCLIB](https://lrclib.net) (can be turned off); every answer is kept on the phone, so each song
  is looked up once (a "none found" is retried after a week, or with **Search again**).
- **Your last queue comes back** after a restart, at the same song and position.
- **Play queue sync between devices**: your queue, song and position are saved on your server (on
  every song change, pause and when you leave the app, and every 5 minutes while playing), and
  NaviCtrl offers to continue a queue saved on another device or app (with where and when it was
  saved), or on request with **Resume from another device**.
- **Gapless playback**, **crossfade** (up to 12 seconds, skipped between songs that run on from the
  same album) and **ReplayGain** (track or album, with preamp and clipping prevention).
- **Equalizer** with ten presets or your own levels for five bands, and bass boost.
- **Parametric equalizer**: up to 10 bands (peak, low shelf, high shelf) with frequency, gain and
  width, a preamp, a curve of the result and a warning when it would clip. Both equalizers are
  NaviCtrl's own filters inside the player, so they work on any output.
- **Downloads** of songs, albums and playlists for offline listening, original or converted (MP3,
  Opus or AAC at the bitrate you pick), with Wi-Fi only, a space limit, resume after a dropped
  connection, and a Downloads page with progress, retry and remove. Downloads that were waiting
  when the phone restarted carry on at login.
- **Keep played music on the phone**: streamed songs are cached (512 MB to 8 GB, or off), so replays
  don't hit the network, and optionally **the whole next song is loaded ahead on mobile data** so
  music carries on where reception drops.
- **Streaming quality** for Wi-Fi and for mobile data, and the format the server converts to.
- **Scrobbling** to Last.fm and ListenBrainz through Navidrome ("Report what I play").
- **Share links**: make a public link to a song, album or playlist from its menu; see, copy and
  delete your links under You › Share links (needs `EnableSharing` on your Navidrome server).
- **Scan for new music** on your server (admin accounts), with the library size and last scan.
- **Music on this phone**: no server needed. **Use music on this phone** on the sign-in screen plays
  the songs in your Music folder, with favourites, ratings, play counts, playlists, search, albums
  and artists kept on the phone.
- **Several servers and accounts**, switching with a tap; plain HTTP only after a clear warning.
- **App lock** with its own PIN (at least 6 digits, obvious ones refused) and optional fingerprint
  unlock (fprintd). While locked, your server passwords stay encrypted with the PIN (600,000 rounds
  of PBKDF2 mixed with a key in the keyring); wrong PINs wait 30 seconds and longer; lock again as
  soon as you leave, after 1, 5 or 15 minutes or an hour, or only when the app restarts; change PIN;
  "Forgot PIN?" resets the app. Music and downloads that are running carry on while locked.
- **Export and import of settings** as a file in the Android app's format (no accounts, passwords
  or lock settings in it; lyrics lookup and scrobbling can be switched off by a file, never on).
- **The Ctrl Tonal look** of NaviCtrl 0.20 for Android: every screen built from deep tones of one
  colour (soft light ones in light mode), worked out from the phone's accent colour with **Colour
  from wallpaper** (on by default) or from NaviCtrl's orange; cards as solid rounded blocks, a
  floating pill tab bar that blurs what scrolls under it (solid with **Reduce transparency**), switches that tick, system fonts only.
  **Light, dark and pure black** themes. **English, Dutch, French and German**, following the phone's language.
- **Privacy**: no telemetry. NaviCtrl talks to your own Navidrome server, and to LRCLIB only for
  lyrics your server doesn't have (sending only the song's title, artist, album and length). The
  download list, the saved queue, cached lyrics and the extras of music on this phone are encrypted
  on the phone with a key in the keyring; a file that can't be opened is never written over, and the
  app offers **Try again** and **Start empty**.
- A hidden easter egg on the Now playing screen.

Not possible on Phosh: **Hide in screenshots** and **Hide in recent apps** (apps can't keep their
windows out of screenshots or the app switcher there; the settings are kept in backups), and the
**Notifications** section of Android's settings (Phosh shows the music controls on the lock screen
without a notification permission to grant). Android's share sheet becomes "copy the link", and the
phone's own equalizer becomes NaviCtrl's five-band equalizer with Android's built-in presets.
"Forgot PIN?" asks for your fingerprint first when one is enrolled, as Phosh offers apps no way to
ask for the phone's own screen lock. Music on this phone reads the Music folder instead of
Android's media library. "Colour from wallpaper" uses the accent colour chosen in the phone's
settings, as Phosh has no wallpaper colours.

## Build

```sh
scripts/make-sysroot.sh                            # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                   # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh    # build and install into the phone's ~/.local
scripts/make-release.sh                            # the release tarball
cargo run                                          # run on this computer for testing
cargo test                                         # unit tests (cargo test -- --ignored asks LRCLIB live)
python3 -I scripts/i18n.py table . <NaviCtrl Android>/app/src/main/res   # translation tables
```

`NAVICTRL_TEST=1` runs a separate test instance (its own app ID and keyring items; point
`XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` at a temporary folder too).

For checking screens on a device: `NAVICTRL_TAB=search`, `NAVICTRL_PAGE=you` (or `settings`,
`equalizer`, `downloads`, `shares`, `accounts`, `album/<id>`, `artist/<id>`, `playlist/<id>`,
`now-playing`, `panel/lyrics`, `shuffle-all`, `play-album/<id>`, …, several separated by commas),
`NAVICTRL_THEME=light`, `NAVICTRL_SEARCH=<text>`, `NAVICTRL_MUSIC_DIR=<folder>` (music on this
phone from another folder) and `NAVICTRL_SIGNIN='<address>|<user>|<password>'` or `local` (signs
in when there's no account yet). `NAVICTRL_TEST_FRAMES=12` (test instances) scrolls the visible tab for 4 s after
12 s and prints the frame times (`CTRL_BLUR=0` turns the tab bar's blur off, `CTRL_BLUR_RADIUS=20` sets its radius).

## License

GPL-3.0-only, like NaviCtrl. © VKNXWorks. NaviCtrl is an independent app and isn't made by or
affiliated with the Navidrome project.
