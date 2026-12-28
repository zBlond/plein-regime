# Plein Régime

[Français](README.md)

Plein Régime prepares a Windows PC for a game, measures what that changes, then puts everything back.

![History page of Plein Régime](docs/historique.png)

*History page, in French, with sample figures. The app is available in English.*

## What it does

- **Boost**: closes or slows down the background apps you allow, frees memory, pauses Windows downloads and sets the power plan to its fastest mode.
- **Measure**: frames per second, worst moments, stutters, memory and temperature, with and without the boost. A difference is shown only when it is larger than chance.
- **Overlay**: the readings you pick in a corner of the screen. The mouse goes through it in game.
- **Explain**: after each session, the app says what held the game back and what to change.
- **Put back**: every setting is restored at the end of the session, even after a crash or a shutdown.

Games found on their own: Wuthering Waves, The Seven Deadly Sins: Origin, Valorant, Roblox, Minecraft with TLauncher and Steam games. You can add others.

## Install

1. Download `PleinRegime-X.Y.exe` from the [latest release](https://github.com/zBlond/plein-regime/releases/latest).
2. Put it in its own folder and open it. There is no installer.

It needs Windows 10 or 11, 64-bit. Windows may show "Windows protected your PC", because the app has no paid certificate: choose "More info", then "Run anyway". It then asks for administrator rights, needed to change the power plan and the services.

## What it changes on the PC

| When | What | How it is undone |
|---|---|---|
| During a session, for the options you keep on | power plan, Game Mode, graphics card chosen for the game, priorities, animations, notifications, second screen; the WSearch, SysMain, DiagTrack, BITS and DoSvc services are paused; allowed background apps are closed | on its own, at the end of the session |
| Windows page, only on request | Copilot at startup, Edge in the background, web search in Start, suggested apps, statistics sent to Microsoft, startup apps | "Put all back" |
| Settings page | desktop shortcut, scheduled task for "Start with Windows" | the same switches |

It never touches the antivirus, the firewall or Windows Update. It does not read or modify games protected by an anti-cheat, and adds nothing to their folders.

## Uninstall

1. Windows page: click "Put all back".
2. Settings page: turn off "Start with Windows" and "Desktop shortcut".
3. Right-click the icon near the clock, then "Quit".
4. Delete the program and the `%APPDATA%\PleinRegime` folder (settings, history and pictures).

## Privacy

The app has no account, no ads and no usage statistics. Settings, sessions and the log stay in `%APPDATA%\PleinRegime`, on your PC.

It contacts only these sites, never during a session:

| Site | Why | What is sent |
|---|---|---|
| Microsoft Store and Steam | download the picture of a game once | the game's number, or its name if it comes from Epic or was added by hand |
| GitHub | look for a new version and download it | nothing beyond the request; "Automatic updates" turns it off |

Like any site, they see your IP address. Their policies: [Microsoft](https://privacy.microsoft.com/en-us/privacystatement), [Steam](https://store.steampowered.com/privacy_agreement/), [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

## Code signing policy

The program does not have a signature that Windows recognises yet. The rules for when it does:

- Only programs from this repository are signed. GitHub builds them from the code shown here, with [construire.yml](.github/workflows/construire.yml).
- Each release is approved by hand before it is signed.
- Author, reviewer and approver: [zBlond](https://github.com/zBlond).

Updates already carry their own signature: the app rejects a file that does not come from the author.

## License

Plein Régime is free software under the [GNU GPL](LICENSE), version 3 or later. It comes without any warranty.

© 2026 zBlond. Components by other authors keep their own licenses: [LICENCES-TIERS.txt](LICENCES-TIERS.txt), and `assets` for the Onest font and the Lucide icons.
