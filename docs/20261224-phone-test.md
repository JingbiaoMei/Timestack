# The phone test

2026-12-24

The phone test (**Settings → Phone test**) shows the phone's chip, memory and Android version, and
what each camera lets other apps do: RAW support, the longest exposure and the ISO range. Then it
measures:

| Test | What it does |
|---|---|
| Compute | A 61 MP alignment warp, a lighten blend, and a 20-frame sigma-clipped mean, on synthetic frames |
| Storage | Writes 1 GB to the app's cache, flushes it, and reads it back |
| Your files | Decodes each file you add with the Rust engine and with Android's own decoder. For JPEGs it also times a star-trail run; for raw files a demosaic and 4 decodes at once |
| Heat test | 5 minutes of continuous work, noting speed, thermal status and battery temperature every 10 s |

Nothing leaves the phone unless you tap **Share results**, which sends the report (JSON text) to an app
you choose. The report is also saved in the app's folder.

Results from a OnePlus 15 and a Galaxy S22 Ultra are in [the plan](20261212-plan.md#measured-speeds).

## Use

In **Settings → Phone test**:

1. Copy test files to the phone. For example, a Sony JPEG and ARW through a USB-C card reader, plus a
   photo and a RAW (DNG) from the phone's camera.
2. Tap **Add files**, pick them, then **Run tests**. It takes a few minutes; keep the app open.
3. Optionally tap **Heat test (5 min)**.
4. Tap **Share results**.

## Run it from a computer (adb)

With the phone connected over USB or wireless debugging, and unlocked:

```bash
scripts/build_android.sh
scripts/phone_test.sh [--heat 300] DSC00001.ARW DSC00001.JPG phone.dng
scripts/phone_stack.sh [--mode lighten|comet|mean|median|hdr|darken|latest] [--line-up] [--format jpeg|tiff] [--video 4k|hd] [--plain] [--time-lapse] DSC*.jpg
```

`phone_test.sh` installs the APK and copies the files into the app's folder
(`/sdcard/Android/data/io.github.jingbiaomei.timestack/files/test-files/`; the app adds files found
there). It then starts the run and shows its progress. The results are saved in `output/phone/`. If
the phone disconnects, the run carries on in the app: reconnect and run `phone_test.sh --fetch`.

`phone_stack.sh` copies the JPEGs into the app's `stack-input` folder, stacks them on the phone and
copies the results (picture and video) to `output/phone/`. `--video` adds a video of the stack
building up, as the app's Stack and time lapse does, or with `--plain`, a plain time lapse.
`--line-up` lines the photos up first (average, without passers-by and HDR).
`--time-lapse` makes only the video, as the app's Time lapse does (`--mode latest` for a plain one).
It follows the job through `last-job.log` in the app's folder, as some phones drop the app's log
lines. In a debug build, `adb shell am start -n io.github.jingbiaomei.timestack/.MainActivity --es
run new --es make both` (or `stack`, `timelapse`) opens that screen with the JPEGs in `stack-input`
chosen, to try the screens without the system's file picker. Without files, it stacks the JPEGs
already in `stack-input` again. Over a slow connection, `--no-install` and `--no-pull` skip installing the APK
and copying the results back.

To pair a phone for wireless debugging, turn on **Developer options → Wireless debugging** and tap
**Pair device with pairing code**. Then run `adb pair IP:PORT` with the address and code shown, and
`adb connect IP:PORT` with the address on the Wireless debugging screen. This also works through a
VPN such as Tailscale, with the phone's VPN address and the ports shown on the phone. A phone already
allowed over USB still needs pairing once.
