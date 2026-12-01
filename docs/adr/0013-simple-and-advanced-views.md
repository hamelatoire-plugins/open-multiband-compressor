---
status: accepted (built)
---

# Simple and advanced views

The window has two views, picked with SIMPLE and ADVANCED at the top, next to the PRESET menu. The menu works the same in both.

- **Simple** (the default) shows the spectrum with the two crossover handles, each band's Threshold, Ratio and Makeup with its solo, mute and bypass and its gain reduction meter, Output and Mix, and the input and output meters. The band strips have one row of knobs, so the spectrum takes the height the second row gave up.
- **Advanced** adds each band's Knee, Attack and Release, and Input, Stereo link and Detection.

The simple view keeps what most people reach for on a multiband compressor: where the bands split, how hard each is compressed and how loud it comes back. Attack, release and knee shape each band's compression more finely, and the factory presets set them per band (ADR 0011). Input, Stereo link and Detection are set once and left alone in most sessions, and Output covers the level change Input would make.

The view only changes what's drawn. Every parameter stays the same in both views: hidden ones keep their values, keep shaping the sound, and stay automatable. Switching views never changes the audio, and no parameter ID changes.

When a control the simple view hides is away from its default, the simple view says so in orange under Output and Mix ("Also set in Advanced: Attack, Release, Knee, Detection"). Clicking that line opens the advanced view. `MultibandParams::hidden_changes` decides what counts, and names a per-band control once if any band's is changed. Every factory preset sets the bands' attack, release and knee, so the line shows after picking one. That is intended: the preset is shaping the sound with controls this view hides.

The view is saved with the session in a `#[persist = "advanced_view"]` field, not a parameter, so hosts don't list it among the automatable parameters. The window keeps its size in both views.

## Considered Options

- **Hide the advanced controls behind a collapsible panel that grows the window:** hosts handle a plugin resizing itself unevenly, and the window size is the user's choice.
- **Reset the hidden controls when switching to simple:** switching views would change the sound, and switching back would lose settings.
- **A parameter for the view:** it would show up in the host's automation list, and automating a view makes no sense.
- **Name each changed band's control ("Low attack, Mid attack, …"):** after any preset that is nine names or more, too long to read at a glance. The advanced view shows which band is which.

## Consequences

- `advanced_view` is a saved identity like the parameter IDs: renaming it resets every saved session to the simple view.
- A new control has to be put in one view or the other. If it goes in the advanced view only, add it to `hidden_changes`.
- `simple_view_flags_hidden_controls_that_shape_the_sound` and `the_view_is_saved_with_the_session` cover the warning and the saving. How the views look still needs checking in a host or the standalone.
- The pattern is Open Compressor's (its ADR 0012).
