<div align="center">

<img src="screenshots/icon.png" width="112" alt="TK Share logo">

# TK Share

**See and control your Android phone on your Windows PC. Over Wi-Fi, with no cable, no account and no cloud.**

[![Latest release](https://img.shields.io/github/v/release/TKaanYT/TK-Share?label=download&color=22d3ee)](https://github.com/TKaanYT/TK-Share/releases/latest)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Android-blue)
[![Downloads](https://img.shields.io/github/downloads/TKaanYT/TK-Share/total?color=10b981)](https://github.com/TKaanYT/TK-Share/releases)

[Türkçe](README.tr.md)

![Phone screen on the PC](screenshots/live.png)

</div>

## What it does

- Shows the phone's screen live on the PC, and lets you use it with mouse and keyboard if you add that part.
- Lets in exactly **one** computer: the one whose QR code you scanned. The phone always shows which PC is connected.
- Finds the phone by itself and reconnects after a Wi-Fi dropout.
- Stays small: the PC program is a single 1.8 MB file written in Rust and used 60 to 70 MB of memory in our tests.

The interface is in Turkish for now.

## Install

You need a 64-bit Windows 11 PC and a phone with Android 10 or newer, on the same network. Windows 10 should work too, but has not been tested.

1. Open the [latest release](https://github.com/TKaanYT/TK-Share/releases/latest).
2. PC: download `TK-Share_X.Y.Z_windows.zip`, extract it, and run `TK Share.exe`. There is no installer.
3. Phone: download and install `TK-Share_X.Y.Z_android.apk`.
4. On the phone, tap **QR kodu tara** (scan QR code) and scan the code on the PC.
5. Tap **Paylaşımı başlat** (start sharing) and allow the whole screen.

> The files are not signed with a paid certificate, so Windows SmartScreen may warn you: **More info → Run anyway**. Google Play Protect may ask to scan the app, because it is new. Only download TK Share from this page, and leave Play Protect on.

## Control from the PC (optional)

The downloaded app can only show the screen. Touching and typing need Android's accessibility service, so that part is separate and you add it yourself, once. It needs Android 11 or newer.

1. The setup page opens by itself the first time a phone without control connects. Later you can press **Kur** at the bottom of the PC window.
2. On the phone, open **Developer options → Wireless debugging → Pair device with pairing code**.
3. Type the 6-digit code on the PC. By doing so you allow this PC to use the phone: TK Share installs the control version, turns on its accessibility permission and switches wireless debugging off again.
4. Start sharing again. From now on control is on at every connection. You can switch it off in the phone app at any time.

Do this on your home network. Keep the `Kontrol eklentisi` folder next to `TK Share.exe`.

| On the PC | On the phone |
|---|---|
| Left click, drag | Tap, swipe |
| Wheel | Scroll |
| Right click or Esc | Back |
| Middle click | Home |
| Keyboard, Ctrl+V | Type, paste |
| F11 | Full screen |

## Security

- **Pairing:** the QR code carries a random 256-bit secret and the PC's key fingerprint from screen to camera. The secret never crosses the network.
- **Two layers of encryption:** TLS 1.3 where both sides prove a pinned key, and AES-256-GCM inside it with keys derived from the QR secret. Someone listening on the Wi-Fi, or running a fake one, has neither.
- **One computer:** pairing a new PC ends the old one's access. Unknown devices are dropped before they receive anything, and the phone counts refused attempts.
- **You stay in charge:** Android asks before every session, a notification stays visible while you share, and control can be switched off on the phone at any time.
- **Local only:** there is no server, no account and no tracking. Addresses outside the home network are refused.
- Both screens show the same 6-digit **security code** (Güvenlik kodu). If they differ, disconnect and pair again.

This is a personal project and has had no independent security audit. If you find a problem, please open an issue without posting working attack details.

## Good to know

- Banking apps and Netflix show a black picture. That is Android's protection and stays as it is.
- The PC plays music, video and game sound. Android leaves out calls and apps that forbid it, and the phone keeps playing too. Android asks for the audio recording permission for this; the microphone is never used.
- Newer Android versions end sharing when you lock the phone.
- Some routers and guest networks keep devices apart. If the phone is not found, type the address it shows under **Telefon bulunamıyor mu?** on the PC.

## Build it yourself

See [docs/BUILD.md](docs/BUILD.md). Third-party parts are listed in [THIRD-PARTY.md](THIRD-PARTY.md).
