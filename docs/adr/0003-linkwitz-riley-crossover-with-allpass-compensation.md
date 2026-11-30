---
status: accepted (built)
---

# Linkwitz-Riley crossovers with allpass compensation

The signal is split into three bands by two Linkwitz-Riley 4th-order (24 dB/oct) crossovers. The input is split at the lower frequency `f1`; the upper half is split again at `f2`; the low band goes through a second-order allpass at `f2`. One LR4 split adds back up to an allpass at its frequency, so the mid and high bands add up to `HP(f1)·AP(f2)`, and with the low band's allpass all three add up to `AP(f1)·AP(f2)`: flat in magnitude, with the bands in phase where they overlap. Every filter is a Butterworth section built as the trapezoidal (TPT) state-variable filter from Open Parametric EQ, which gives the low-pass, high-pass and allpass outputs of one section at once and stays well behaved while the crossover frequencies glide.

The crossover frequencies are kept between 20 Hz and 16 kHz and at least half an octave apart (`crossover::spaced`), in the audio and when dragging them in the editor, so the middle band never vanishes.

## Considered Options

- **Linear-phase FIR crossovers:** a perfectly flat sum without phase shift, but thousands of samples of latency and pre-ringing on drums. Mastering-grade multiband compressors offer it as a mode; it can be added later as one.
- **Butterworth (LR2 or plain) crossovers without compensation:** cheaper, but the bands don't sum flat: a bump or a notch at each crossover.
- **Splitting each band straight from the input (parallel band-passes):** simple, but the bands' phases differ where they overlap, so the sum is not flat.

## Consequences

- No latency: the plugin reports none.
- With no band compressing, the output is the input through `AP(f1)·AP(f2)`: same magnitude (tested to within 0.1 dB at 44.1, 48 and 96 kHz), with the phase shifted around the crossovers. `bands_sum_to_the_allpassed_input` checks the sum sample by sample.
- More bands would mean more allpasses: each band needs the allpasses of every split it doesn't go through.
