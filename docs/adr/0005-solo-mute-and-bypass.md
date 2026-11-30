---
status: accepted (built)
---

# Solo, mute and bypass per band

Each band has three switches:

- **Solo** is for listening: while any band is soloed, only the soloed bands are heard, mute is ignored, and so is the Mix knob, so the dry sound doesn't hide the band.
- **Mute** leaves the band out of the compressed sound. The Mix knob still blends in the dry sound, which has every band.
- **Bypass** passes the band without compression or makeup. Its detector and envelope keep running, so turning compression back on doesn't start from nothing, but its gain reduction meter reads zero.

## Considered Options

- **Solo that respects the mix:** at anything under 100 % the dry sound would play every band, which defeats soloing.
- **A single band "mode" switch (on, bypass, mute, solo):** fewer parameters, but solo and mute can't then combine across bands the way a mixer's do.

## Consequences

- `mute_and_solo_pick_the_bands_heard` and `bypass_leaves_the_band_uncompressed` guard this.
