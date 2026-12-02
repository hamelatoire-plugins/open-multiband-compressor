---
status: accepted (built)
---

# Factory presets

A PRESET menu in the header offers starting points: Gentle Master Glue, Broadcast Loudness, De-Mud Low Mids, Bass Tightener, Vocal Smoother, Drum Bus Punch and Parallel Squash. They live in `src/presets.rs` as lists of parameter values by ID, in plain units (switches 0 or 1, Detection by its index, each band's parameters with `_1` … `_3` appended).

- **A preset sets every parameter except the kept ones.** Any parameter a preset doesn't list goes back to its default, so a preset always lands on the same sound whatever was set before. That includes the crossovers, which are part of what a preset is for (De-Mud Low Mids only works with its middle band at 200–600 Hz), and Input, since the thresholds are written for the level it sets. The kept ones (`KEPT`) are Output, which matches the plugin's level to the session, and each band's Solo and Mute, which are for listening to one band. Mix and Bypass are not kept: Parallel Squash needs its own mix, and bypass changes the sound.
- **Presets go through the host.** Applying one sets each parameter with a begin/set/end gesture through the `GuiContext`, like a knob move, so the host can undo it and records it as automation.
- **The menu shows "Custom" once a knob moves.** It shows the name of the preset every parameter still matches, or "Custom" when none does. Moving a kept control doesn't count. Hovering a preset shows what it's for.
- **Bands a preset doesn't compress are set to 1:1.** De-Mud Low Mids and Bass Tightener leave their other bands at a 1:1 ratio rather than bypassed, so turning a ratio up is all it takes to bring one in.
- **Only downward compression.** The ratio doesn't go under 1:1, so there's no upward-compression preset; Parallel Squash gets its dense, detailed sound by blending heavy compression under the dry sound.

## Considered Options

- **Host presets only (CLAP/VST3 preset files):** each host shows them differently and some not at all; the menu is the same everywhere. Hosts can still save their own presets as usual.
- **Leave unlisted parameters alone:** a preset would sound different depending on what was set before, and the menu couldn't tell whether it still applies.
- **Set the parameters directly instead of through the host:** the host wouldn't know they changed, so undo, automation and the host's display would be out of step.
- **Keep Input as well as Output:** it would let a preset be driven harder, but the thresholds would then mean something different each time.

## Consequences

- A new parameter goes back to its default whenever a preset is applied. Give it a value in the presets that need one, or add it to `KEPT`.
- `nan_free_through_every_preset`, `presets_name_real_parameters_in_range` (which also checks the preset crossovers are already half an octave apart) and `an_applied_preset_is_recognised_until_a_knob_moves` cover the presets; how they sound still needs listening to.
- The factory preset menu isn't saved: it's worked out from the parameters, so a session reopens on the preset it still matches. The selected user preset's name is saved with the session instead (ADR 0014).
