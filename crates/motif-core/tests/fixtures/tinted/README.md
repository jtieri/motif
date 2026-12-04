# Base16 and Base24 fixtures

`schemes/` holds schemes copied unchanged from
[tinted-theming/schemes](https://github.com/tinted-theming/schemes) at commit
`6f92e2d42f1ecff784a7a7b2e1dc9da00a97b8b6`, MIT licensed as stated in
`LICENSE`. They were chosen to cover dark and light Base16 and Base24
schemes, a `.yml` file, comments and uppercase hex digits, and names with
accents, punctuation and no capitals.

`cases/` holds schemes written for motif's tests: `legacy.yaml` is the
legacy-format example from tinted-theming's styling guidelines, and
`no-variant.yaml` is a light scheme with neither a `system` nor a `variant`.

For each scheme, `expected/NAME.tsv` lists the theme motif reads from it and
`expected/NAME.json` is the palette `motif import` makes from that theme.
`tests/tinted_golden.rs` checks both and rewrites them when run with
`MOTIF_BLESS=1`.
