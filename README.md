# Open Multiband Compressor

A three-band compressor in VST3 and CLAP formats (plus Audio Unit on macOS), written in Rust
with [nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui.

<img src="docs/screenshots/simple.png" alt="Open Multiband Compressor's simple view: the spectrum with the two crossover handles and each band's filter shape, input and output meters, three band strips with solo, mute and bypass, a gain reduction meter and Threshold, Ratio and Makeup knobs, and Output and Mix, with an orange line naming the advanced controls the preset set" width="760">

- **Three bands** split by **Linkwitz-Riley 24 dB/oct crossovers** that add back up flat (to
  within 0.1 dB) when nothing is compressing. Drag the crossovers on the spectrum, from 20 Hz
  to 16 kHz; they stay at least half an octave apart.
- Per band: **Threshold** from -60 to 0 dB, **Ratio** from 1:1 to **∞:1**, a **soft Knee** up
  to 24 dB, **Attack** from 0.05 to 250 ms, **Release** from 5 ms to 2.5 s and **Makeup** gain.
- Per band: **Solo** (hear only the soloed bands), **Mute** (leave the band out) and **Bypass**
  (no compression).
- **Input** and **Output** gain, **Mix** of the compressed sound with the dry one for parallel
  compression, **Stereo link** from 0 % to 100 %, and **Peak** or **RMS** detection.
- A **spectrum** of the sound before and after, with each band's filter shape moved by its
  gain reduction and makeup, a **gain reduction meter** per band, and **input and output
  meters**.
- **Factory presets** in the PRESET menu: Gentle Master Glue, Broadcast Loudness, De-Mud Low
  Mids, Bass Tightener, Vocal Smoother, Drum Bus Punch and Parallel Squash. Each sets the
  crossovers and every band, through the host so it can be undone; the menu reads Custom once a
  knob moves. The output gain and the solo and mute switches stay as they are.
- **User presets**: **Save** the current settings under a name, pick them from the same menu
  under the factory presets, and **Delete** them. Each is a JSON file you can back up or
  share, in `Documents\Hamelatoire\Open Multiband Compressor\Presets` on Windows,
  `~/Documents/Hamelatoire/Open Multiband Compressor/Presets` on Linux and
  `~/Library/Audio/Presets/Hamelatoire/Open Multiband Compressor/Presets` on macOS; **Folder**
  opens it. The menu remembers the preset with the project. See
  [ADR 0014](docs/adr/0014-user-presets.md).
- **Simple and advanced views**, picked at the top. The simple view (the default) has the
  crossovers, each band's Threshold, Ratio, Makeup, solo, mute and bypass, and Output and Mix.
  The advanced view adds each band's Knee, Attack and Release, and Input, Stereo link and
  Detection. Hidden controls keep working, and the simple view names any that are changed in an
  orange line; click it to open the advanced view. The view is saved with the session.

  <img src="docs/screenshots/advanced.png" alt="The advanced view: each band strip has a second row of knobs for Knee, Attack and Release, and the global panel has Input, Output, Mix, Stereo link and Peak or RMS detection" width="760">
- No latency. Mono or stereo. Drag the corner to resize the window. Drag a knob up or down to
  turn it, hold Shift for fine steps, and double-click to reset it.

## How it works

The input gain feeds the crossover ([`src/crossover.rs`](src/crossover.rs)): an LR4 split at
the lower frequency, another on the upper half at the higher frequency, and an allpass at the
higher frequency on the low band, so the three bands sum to the input through two allpasses,
flat in magnitude (ADR 0003). Each band has its own feed-forward compressor, built from Open
Compressor's blocks in [`src/dynamics/`](src/dynamics): the detector measures the band's level,
the stereo link blends the channels' levels, the soft-knee curve turns it into a gain reduction
and the attack and release smooth that before it's applied with the makeup (ADR 0006). Solo,
mute and bypass pick what is summed (ADR 0005). The dry sound goes through the same allpasses
as the bands, so the Mix knob blends the two without comb filtering (ADR 0004).
[`src/multiband.rs`](src/multiband.rs) wires it together. Everything is allocated before
playback starts, so the audio thread never allocates.

Decisions behind the design, and the alternatives that were turned down, are recorded in
[`docs/adr/`](docs/adr). Check there before changing how something works. An ADR marked
`proposed` isn't built on `main` yet.

## Building

```sh
cargo xtask bundle multiband_compressor --release
```

This writes `target/bundled/OpenMultibandCompressor.vst3` and `OpenMultibandCompressor.clap`. On Windows, copy them to
`C:\Program Files\Common Files\VST3` and `C:\Program Files\Common Files\CLAP`, or use the
installer below.

Every push to `main` and every pull request is built for Windows, Linux and macOS (universal:
Apple Silicon and Intel) by `.github/workflows/build.yml`. The bundles are attached to each run
as artifacts. A pull request that only changes the website or documentation (`site/`, `docs/`,
`.claude/`, `.github/workflows/pages.yml` or any `.md` file) skips the build steps, so its
required checks pass at once.

The macOS build also has `OpenMultibandCompressor.component`, an Audio Unit for Logic, GarageBand and other
hosts that only load Audio Units. It's the CLAP wrapped with
[clap-wrapper](https://github.com/free-audio/clap-wrapper), with the CLAP inside it, so it works
on its own. To build it on a Mac, run `./au/build.sh` after
`cargo xtask bundle-universal multiband_compressor --release`. CI checks it with Apple's `auval`.

The macOS builds aren't signed, so macOS blocks them at first. After copying them to
`~/Library/Audio/Plug-Ins/VST3`, `~/Library/Audio/Plug-Ins/CLAP` and
`~/Library/Audio/Plug-Ins/Components`, clear the quarantine flag with
`xattr -dr com.apple.quarantine` on each bundle.

There's also a standalone app:

```sh
cargo run --release --bin multiband-compressor-standalone -- --input-device ""
```

An empty `--input-device` lists the available inputs. Pass one of the names to compress it. If
WASAPI complains about the buffer size, pass `--sample-rate` and `--period-size` to match the
interface, such as `--sample-rate 44100 --period-size 1024`.

### Installing on Windows with the wizard

Download `open-multiband-compressor-<version>-windows-setup.exe` from the
[latest release](https://github.com/hamelatoire-plugins/open-multiband-compressor/releases/latest) and run
it. It asks for administrator rights, then has a checkbox for each format: VST3 goes to
`C:\Program Files\Common Files\VST3` and CLAP to `C:\Program Files\Common Files\CLAP`. Run it
again to update. The installer isn't signed, so SmartScreen may warn about it. Choose
"More info", then "Run anyway".

To build the installer yourself, install [Inno Setup](https://jrsoftware.org/isinfo.php) 6,
bundle the plugin, then run `installer/windows/build.ps1`:

```powershell
cargo xtask bundle multiband_compressor --release
./installer/windows/build.ps1
```

It writes the installer to `target/installer/`.

### Installing on macOS with the installer

Download `open-multiband-compressor-<version>-macos.pkg` from the
[latest release](https://github.com/hamelatoire-plugins/open-multiband-compressor/releases/latest) and open it.
Choose **Customize** to untick formats. The plugin (universal: Apple Silicon and Intel) goes to
`/Library/Audio/Plug-Ins/VST3`, `.../CLAP` and `.../Components` (the Audio Unit),
so the installer asks for an administrator password. Open a newer one to update.

The package isn't signed or notarized yet, so macOS refuses to open it at first:

- **macOS 15 Sequoia and later:** click **Done**, open **System Settings → Privacy & Security**,
  scroll down to the message about the package and click **Open Anyway**, then confirm with your
  password.
- **macOS 14 and earlier:** Control-click (or right-click) the package in Finder, choose
  **Open**, then **Open** again in the dialog.

Plugins installed by the package aren't quarantined, so they load without the `xattr` step the
zip needs. If you copied the plugin to `~/Library/Audio/Plug-Ins` before, delete that copy so
your host doesn't list it twice. macOS has no uninstaller for packages: to remove the plugin,
delete its bundles from the folders above, then forget its receipts:

```sh
pkgutil --pkgs | grep com.hamelatoire.open-multiband-compressor
sudo pkgutil --forget com.hamelatoire.open-multiband-compressor.vst3   # and .clap, .au
```

To build the package yourself on a Mac, bundle the plugin and the Audio Unit as above, then run
`./installer/macos/build.sh`. It writes the package to `target/installer/`. See
[ADR 0012](docs/adr/0012-macos-installer-with-pkgbuild.md).

### Installing on Linux with a package

Each release has a package for each distribution family, from the
[latest release](https://github.com/hamelatoire-plugins/open-multiband-compressor/releases/latest):

- Debian and Ubuntu: `open-multiband-compressor-<version>-linux-amd64.deb`, with `sudo apt install ./<file>`
- Fedora: `open-multiband-compressor-<version>-linux-x86_64.rpm`, with `sudo dnf install ./<file>`
- Arch: `open-multiband-compressor-<version>-linux-x86_64.pkg.tar.zst`, with `sudo pacman -U ./<file>`

The plugins go to `/usr/lib/vst3/OpenMultibandCompressor.vst3` and `/usr/lib/clap/OpenMultibandCompressor.clap`,
where hosts look by default. Installing needs root. Remove the plugin with the same package manager:
`sudo apt remove open-multiband-compressor`, `sudo dnf remove open-multiband-compressor` or
`sudo pacman -R open-multiband-compressor`.

Without root, copy the bundles into `~/.vst3` and `~/.clap` from the zip instead. Then your host
may list the plugin twice if the package is installed too.

To build the packages yourself, bundle the plugin, then run `./installer/linux/build.sh`. It
builds whichever of `dpkg-deb`, `rpmbuild` and `makepkg` is installed, and writes to
`target/installer/`. Run `makepkg` as a normal user. See
[ADR 0015](docs/adr/0015-linux-packages.md).

## Tests

```sh
cargo test --lib
```

The tests check that the bands sum to the allpassed input sample by sample and flat in
magnitude (within 0.1 dB) at 44.1, 48 and 96 kHz, that each band passes its own range and is
6 dB down at its crossovers, that the drawn filter shapes match the measured ones, that moving
the crossovers doesn't click, that neutral settings are flat at every mix and sample rate, that
a band's compression only affects its own range and its own gain reduction meter, solo, mute
and bypass, makeup and the global gains, that half mix is coherent with the dry sound, the
stereo link, that nothing turns into NaN or denormals under abuse, that processing never
allocates, that every preset names real parameters in range, compresses without NaNs and is
recognised until a knob moves, that user presets round-trip through their files, survive unknown
and missing parameters, skip bad files and get safe file names, plus Open Compressor's tests of
the curve, detector and envelope.

## Releases

To publish a [release](https://github.com/hamelatoire-plugins/open-multiband-compressor/releases), add a
label to the pull request before merging it:

| Label           | Example         |
| --------------- | --------------- |
| `release:patch` | 0.1.4 → 0.1.5   |
| `release:minor` | 0.1.4 → 0.2.0   |
| `release:major` | 0.1.4 → 1.0.0   |

A merge without one of these labels publishes nothing. The release has the VST3 and CLAP
bundles for Windows, Linux and macOS attached, the Audio Unit in the macOS zip, the Windows and macOS
installers, and the Linux packages (.deb, .rpm and Arch). To publish a specific version, push a tag such as `v0.2.0`. See
[ADR 0008](docs/adr/0008-release-label-on-the-pull-request.md).

After a release, run `/update-website` in Claude Code. The skill in
`.claude/skills/update-website/` compares the site in `site/` with what the release contains,
then opens a pull request for whatever is out of date.

## Licence

GPL-3.0-or-later; see `COPYING`.
