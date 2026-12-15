# Android testing

How to run Lizard on the WSL emulator or on a real Android phone or tablet.
Everything runs from WSL. No Windows admin rights or Windows Android tools are needed.

## 1. Emulator (quick functional checks)

```bash
emu            # tablet: Lizard_Tablet_Lite (Android 15, 1920x1200)
emu phone      # phone:  Lizard_Phone_Lite (Android 15, Pixel 8 screen)
emu stop       # shut down the running emulator
```

Build for the emulator's x86_64 CPU. The phone build in section 2 writes to the
same APK path, so rebuild whenever you switch between emulator and phone:

```bash
cd lizard-epub-reader && npm run tauri -- android build --debug --apk --target x86_64
```

Wait for the emulator to boot, then install:

```bash
adb wait-for-device
```

```bash
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

The emulator runs nested inside WSL's virtual machine, so animations are still
choppy (typical frame about 120 ms). Use it to check that features work and
layouts look right. To judge how page turns *feel*, use a real device.

## 2. Real phone or tablet over Wi-Fi

The phone and your PC must be on the **same Wi-Fi network**. Guest or corporate
networks that isolate devices from each other will block this; a home network
or a phone hotspot works.

### One-time: turn on developer options and Wireless debugging

1. On the phone, open **Settings > About phone** and tap **Build number** seven times.
2. Go to **Settings > System > Developer options**.
3. Turn on **Wireless debugging** (needs Android 11 or later), and confirm the prompt.

### Pair the phone with WSL (once per PC)

1. In **Wireless debugging**, tap **Pair device with pairing code**. The phone
   shows a 6-digit code and an `IP address & Port` used only for pairing.
2. In WSL, run the command below with the pairing IP:port shown on the phone,
   then type the 6-digit code when asked:

```bash
adb pair 192.168.1.50:37123
```

### Connect (each session)

The main **Wireless debugging** screen shows a different `IP address & Port`.
Use that one:

```bash
adb connect 192.168.1.50:41234
```

```bash
adb devices
```

The phone should be listed as `device`. The port changes whenever Wireless
debugging is switched off and on, so repeat `adb connect` with the new port.

### Build and install the phone build

Phones use ARM64, not the emulator's x86_64:

```bash
cd lizard-epub-reader && npm run tauri -- android build --debug --apk --target aarch64
```

```bash
adb -s 192.168.1.50:41234 install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

`-s` picks the phone when an emulator is also connected. Lizard then appears in
the phone's app drawer.

### Live reload while developing (optional)

```bash
cd lizard-epub-reader && npm run tauri -- android dev
```

This needs the phone to reach the Vite dev server on your PC. WSL's default NAT
networking hides it, so the installed-APK route above is the reliable one.

### When you are done

Turn off **Wireless debugging** (or Developer options) on the phone. While it is
on, any paired computer on the same network can install apps on the phone.

## Troubleshooting

| Symptom | Fix |
|---|---|
| `adb pair` or `adb connect` times out | Check both devices are on the same Wi-Fi network and that it doesn't isolate clients. Try a phone hotspot. |
| `failed to authenticate` | Pair again: the pairing code and port expire after a minute or so. |
| `INSTALL_FAILED_NO_MATCHING_ABIS` | You installed the x86_64 emulator build on a phone. Build with `--target aarch64`. |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | A build signed with another key is installed. Uninstall Lizard on the device first (this deletes its library data). |
| Device shows as `offline` | Turn Wireless debugging off and on, then `adb connect` with the new port. |
