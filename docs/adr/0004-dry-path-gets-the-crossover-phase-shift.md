---
status: accepted (built)
---

# The dry sound gets the crossovers' phase shift

The Mix knob blends the compressed sound with the dry one for parallel compression. The bands' sum is the input through two allpasses ([ADR 0003](0003-linkwitz-riley-crossover-with-allpass-compensation.md)), so mixing it with the untouched input would comb-filter around the crossovers: at 50 % mix and no compression, the level would dip where the phase shift nears 180°. The dry sound therefore runs through the same two allpasses (`Crossover::allpass`), and dry and wet line up exactly.

## Considered Options

- **The untouched input as dry:** a true bypass at 0 %, but audible notches in between.
- **Linear-phase crossovers with a delayed dry signal:** see ADR 0003.

## Consequences

- Mix at 0 % is not a bit-exact bypass: it has the crossovers' phase shift (its magnitude is flat). Hosts' own bypass is the true bypass.
- `half_mix_is_coherent_with_the_dry_sound` guards this.
