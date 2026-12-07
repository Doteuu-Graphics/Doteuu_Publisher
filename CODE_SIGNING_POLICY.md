# Code signing policy

> Status: **releases are not code-signed yet.** Our application to the SignPath Foundation open
> source program was not accepted (2026-11-30), and another signing method is being chosen. Until
> then Windows may show a SmartScreen warning. Every release lists the SHA-256 hash of each file
> in `SHA256SUMS.txt`, and the built-in updater installs a file only when its hash matches.
> (아직 코드 서명이 없어요. SignPath Foundation 무료 서명은 받지 못해 다른 방법을 고르는 중이에요.
> 릴리스마다 `SHA256SUMS.txt`에 파일별 SHA-256이 있고, 앱 안 업데이트는 해시가 맞을 때만 설치해요.)

## What is signed

Only release files built by this repository's GitHub Actions workflow
([`.github/workflows/release.yml`](.github/workflows/release.yml)) from the tagged source:
the Windows installer and the portable executable. Once signing is set up, every signing request
is approved by hand.

## Team roles

- Committers and reviewers: [K-SeongWon](https://github.com/K-SeongWon)
- Approvers: [K-SeongWon](https://github.com/K-SeongWon)

All team members use multi-factor authentication for GitHub.

## Privacy

This program will not transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it.

What it connects to, and when:
- **Modrinth** — searching mods and plugins and reading their versions, when the administrator
  searches or adds them.
- **Mod loader sources** (Fabric meta, NeoForged, Minecraft Forge) — the recommended loader
  version when a server is created.
- **FFmpeg download** (BtbN builds on GitHub) — only when the administrator converts a video and
  FFmpeg is not installed; the file is checked against its published hash.
- **GitHub** — only after the administrator connects an account: listing and creating
  repositories, and uploading the publish folder and notices to the repository they chose. The
  token is kept in the operating system's credential store on this PC.
- **GitHub releases of this program** — checking for a new version every 12 hours
  while it runs (can be turned off in the update window), and downloading it when the user
  chooses to install.
- **The system browser** opens only links the administrator clicks.

No analytics, telemetry or advertising. No data is sent to Doteuu.
