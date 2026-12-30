# NaviCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/NaviCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/NaviCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/NaviCtrl-Linux?label=release)](https://github.com/VoidedKN0X/NaviCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

A native GTK4/libadwaita version of [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl), the full
music player for your self-hosted [Navidrome](https://www.navidrome.org/) server, for Linux phones
(postmarketOS/Alpine, Phosh). Written in Rust against Navidrome's Subsonic and own APIs, with the
Ctrl Tonal look of the Android app, and GStreamer as the player. No Android runtime, no emulation,
no web view.

Part of the Ctrl series by VKNXWorks.

## Screenshots

<p><img src="data/screenshots/1-favourites.png" width="200" alt="Favourites from your Navidrome server"> <img src="data/screenshots/2-now-playing.png" width="200" alt="Now playing"> <img src="data/screenshots/3-search.png" width="200" alt="Search"></p>

## Features

Everything NaviCtrl for Android does, on a Linux phone:

- **Songs tab** with your whole library, A to Z or Z to A by title, artist or album, or by date
  added, that opens instantly: songs are fetched a page at a time as they scroll into view, a bubble
  shows the letter (or month) while you scroll, and pulling down at the top refreshes. **Shuffle
  all** plays an endless random queue; **Play** plays the list in its order, topping the queue up as
  it goes. **Downloaded only** shows the songs saved on the phone.
- **Favourites tab** for songs, albums and artists.
- **Star ratings**: rate a song from one to five stars in its menu (in any list and in Now playing);
  rated songs show their stars in the lists. Ratings are kept on your server.
- **Playlists tab** with your playlists and the ones shared on your server: play, shuffle, play
  next, add to the queue or download them, make new ones, rename or delete your own, and remove
  songs (smart and other people's playlists stay read-only).
- **Internet radio**: the stations on your server's list, from the Playlists tab. What a station says is
  on now shows with it, in Phosh's media controls too. A station goes on live after a longer pause, and
  the queue you were in is back after stopping it.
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
  [LRCLIB](https://lrclib.net) (off until you turn it on); every answer is kept on the phone, so each song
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
- **The Ctrl Tonal look** of NaviCtrl for Android: every screen built from deep tones of one
  colour (soft light ones in light mode), worked out from the phone's accent colour with **Colour
  from wallpaper** (on by default) or from NaviCtrl's orange; cards as solid rounded blocks, a
  floating pill tab bar that blurs what scrolls under it (solid with **Reduce transparency**), switches that tick, system fonts only.
  **Light, dark and pure black** themes. **English, Dutch, French and German**, following the phone's language.
- **Short vibrations** when you switch tabs, flip a switch or type your PIN; a firmer one when you
  hold a song and after a wrong PIN. They follow the phone's own feedback setting (feedbackd): on
  silent nothing vibrates. The app has no switch of its own for them.
- **Privacy**: no telemetry. NaviCtrl talks to your own Navidrome server, to LRCLIB only for lyrics your
  server doesn't have (sending only the song's title, artist, album and length), and to a radio
  station you tap. The
  download list, the saved queue, cached lyrics and the extras of music on this phone are encrypted
  on the phone with a key in the keyring; a file that can't be opened is never written over, and the
  app offers **Try again** and **Start empty**.
- A hidden easter egg on the Now playing screen.

Not possible on Phosh: **Hide in screenshots** and **Hide in recent apps** (apps can't keep their
windows out of screenshots or the app switcher there; the settings are kept in backups), and the
**Notifications** section of Android's settings (Phosh shows the music controls on the lock screen
without a notification permission to grant). Android's share sheet becomes "copy the link", and the
phone's own equalizer becomes NaviCtrl's five-band equalizer with Android's built-in presets.
"Forgot PIN?" asks for your phone's password first, as Phosh offers apps no way to
ask for the phone's own screen lock. Music on this phone reads the Music folder instead of
Android's media library. "Colour from wallpaper" uses the accent colour chosen in the phone's
settings, as Phosh has no wallpaper colours.

## Install on your phone (postmarketOS / Alpine, aarch64)

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add navictrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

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

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum NaviCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify NaviCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/NaviCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

NaviCtrl talks only to your own Navidrome or Subsonic servers, to LRCLIB (only once you turn it on) for lyrics your server doesn't have, and to a radio station you tap. That station sees your phone's internet address and NaviCtrl's name and version, nothing of your account; stations without encryption are marked, and what you listen to there isn't saved or scrobbled. Sign-ins are kept encrypted, with a key in the phone's keyring. It has no analytics and writes no log files.
Developers: see [DEVELOPMENT.md](DEVELOPMENT.md).

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/NaviCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## Support the project

NaviCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/NaviCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| **NaviCtrl** (this app) | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0-only, like NaviCtrl. © VKNXWorks. NaviCtrl is an independent app and isn't made by or
affiliated with the Navidrome project.
