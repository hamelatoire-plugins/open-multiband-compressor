---
status: accepted (built)
---

# User presets are JSON files in a per-user folder

Users can save the current settings as a preset of their own, load it later from the same PRESET menu as the factory presets (ADR 0011), and delete it. The design is the one Open Lo-fi settled in its ADR 0016 (`docs/adr/0016-user-presets.md` in the open-lofi repository): all of it is in `src/user_presets.rs`, copied unchanged from there, since the plugins are separate repositories and share no crate. The plugin passes in its name, its CLAP ID, the parameters a preset leaves alone (`presets::KEPT`) and its factory presets.

## Where the files go

One file per preset, `<name>.json`, in:

| System  | Folder                                                    |
| ------- | --------------------------------------------------------- |
| Windows | `Documents\Hamelatoire\Open Multiband Compressor\Presets` |
| Linux   | `~/Documents/Hamelatoire/Open Multiband Compressor/Presets` (the XDG documents folder, else `~/.local/share`) |
| macOS   | `~/Library/Audio/Presets/Hamelatoire/Open Multiband Compressor/Presets` |

The folder is per plugin, the same for every host and format (VST3, CLAP, AU) and every version. The editor's Folder button opens it in the file manager.

## The file

```json
{
  "format": 1,
  "plugin": "com.hamelatoire.multiband-compressor",
  "name": "My Glue",
  "values": { "xover_low": 150.0, "threshold_1": -22.0, "ratio_1": 2.0, "output": 0.0 }
}
```

- `values` has every parameter, by its `#[id]`, in **plain** units, the same form the factory presets use (switches 0 or 1, Detection by its index, each band's parameters with `_1` … `_3` appended).
- The file name is the preset's name in the menu. `name` only brings back characters a file name can't hold.
- `plugin` is the CLAP ID, so a file in the wrong plugin's folder is skipped.

## Compatibility

- **Unknown IDs are ignored**, and **missing IDs go back to their default**, so loading a preset always gives the same sound, the same rule as a factory preset.
- Unknown fields are ignored. `format` goes up only for a change older versions can't read.
- A file that isn't valid JSON, has a value of the wrong type, has a newer `format` or another plugin's ID is skipped, and the menu counts the skipped files. Nothing panics on a bad file.

## Behaviour

- Loading goes through the host (`GuiContext`), one gesture per parameter, like a factory preset, so it's undoable and automatable. The kept parameters (`KEPT`: Output, and each band's solo and mute) are saved in the file but left where they are on loading, so a preset can be auditioned without changing the session's level or the band being listened to.
- The menu shows the selected user preset's name while every parameter matches it, then the factory preset that matches, then "Custom".
- The selected user preset's name is a `#[persist]` field (`user-preset`), so it survives closing the editor and reloading the project. It's only written from the GUI thread and by the host's state loading, never read by `process`.
- Save asks for a name, prefilled with the selected preset's, and asks before replacing an existing file. The file is written to a temporary file and renamed, so a failed write never leaves half a preset. Delete asks first and removes the file.
- All file access is on the GUI thread: when the editor opens, when the menu opens, and on Save, Delete and Folder. The audio thread never touches it.

## Considered Options

- **The host's own preset system:** it differs per host and format, doesn't move between hosts, and CLAP needs a preset-discovery factory nice-plug doesn't provide (ADR 0011).
- **Normalized values:** a range change would silently turn every saved preset into a different sound.
- **One file with every preset:** harder to share one preset, and one bad write loses them all.
- **A shared crate:** the plugins are separate repositories; a copied file with its tests keeps each repository building on its own.

## Consequences

- Changing `Plugin::NAME` moves the presets folder; don't, or move the files.
- A fix to `user_presets.rs` has to be copied to every plugin that has it, including Open Lo-fi.
- A new parameter goes back to its default whenever a user preset is loaded too, as with a factory preset (ADR 0011).
- Keyboard input in the name prompt depends on the host passing keys to the plugin window, like any text field in the editor.
