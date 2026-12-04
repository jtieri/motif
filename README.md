# motif

motif imports color themes from other ecosystems into a matugen-based desktop
palette, and lets you browse and preview them before you import anything.

It reads [Omarchy](https://github.com/basecamp/omarchy) themes (`colors.toml`
and the older `alacritty.toml`) and [Base16 and Base24](https://github.com/tinted-theming/schemes)
schemes, and writes a palette file plus, if you want them, the theme's
wallpapers.

Theme content is treated as data. motif never runs anything a theme ships.

motif is early in development.

## Layout

| Crate | Purpose |
|-------|---------|
| `motif-core` | Theme sources, the neutral theme model, conversion and validation |
| `motif-render` | Preview images drawn as a mockup of the desktop |
| `motif` | The command-line program |

## Usage

```sh
motif import ~/src/omarchy-nord-theme
motif import ~/src/schemes/base16/nord.yaml
```

reads the theme in that folder, or the Base16 or Base24 scheme in that file,
and saves it as a palette in `~/.config/matugen/palettes`. A theme can also be named by an `https://` URL,
by GitHub's `owner/repo`, or by its name in the
[Omarchy catalog](https://omarchy.org), which `motif catalog` lists:

```sh
motif catalog nord
motif wallpapers 'Tokyo Night'
motif import --wallpapers all 'Tokyo Night'
```

A well-known theme such as Gruvbox or Rosé Pine gets its own Neovim, Zed,
GTK and Obsidian themes named in the palette, from a reviewed registry that
`motif registry` lists; motif installs none of them, and `--verbose` says
what provides each.

`motif wallpapers` lists a theme's JPEG, PNG and WebP wallpapers with their
sizes, and `--wallpapers` copies all or some of them into
`~/Pictures/wallpapers/<slug>/`. Each image is decoded in full by a decoder
written in Rust before it is copied, so a damaged or malicious file never
reaches the programs that show wallpapers.
`motif import --help` lists the options, and [docs/mapping.md](docs/mapping.md)
explains where each color of the palette comes from.

A repository is cloned shallow, over `https` only, into
`~/.cache/motif`, with hooks, submodules, Git LFS and symbolic links left out
and its size capped; motif writes each file out itself and checks every one
before reading any. Nothing in a theme is run: `neovim.lua` is parsed for its
plugin and colorscheme names only, and a scheme's YAML is read as data with
its size, nesting and aliases limited. The clone is removed when the command ends.

```sh
motif browse
motif browse -c base16 ~/src/my-themes
```

opens a browser in the terminal over the Omarchy catalog, the themes Omarchy
ships, tinted-theming's Base16 and Base24 schemes, and any theme folders
named. Omarchy's themes and the schemes are fetched once and kept in
`~/.cache/motif` until `--refresh`. The selected theme is shown as a mockup
of the desktop wearing it, with its colors and the pairs of them below WCAG
contrast, and the terminal is retinted with it until the browser ends.
Themes the registry knows are marked, and their ports listed. Browsing
fetches a catalog theme without its wallpapers but the one the mockup is
drawn over. Enter imports the theme as `motif import` does, after showing
what will be written and which wallpapers to copy. `motif browse --help`
lists the keys.

## Building

```sh
cargo build --release
```

`scripts/check.sh` runs the same checks as CI: formatting, clippy, tests and
`cargo deny`.

## License

MIT
