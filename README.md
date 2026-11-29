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
```

reads the theme in that folder and saves it as a palette in
`~/.config/matugen/palettes`. A theme can also be named by an `https://` URL,
by GitHub's `owner/repo`, or by its name in the
[Omarchy catalog](https://omarchy.org), which `motif catalog` lists:

```sh
motif catalog nord
motif wallpapers 'Tokyo Night'
motif import --wallpapers all 'Tokyo Night'
```

`motif wallpapers` lists a theme's wallpapers with their sizes, and
`--wallpapers` copies all or some of them into `~/Pictures/wallpapers/<slug>/`.
`motif import --help` lists the options, and [docs/mapping.md](docs/mapping.md)
explains where each color of the palette comes from.

A repository is cloned shallow, over `https` only, into
`~/.cache/motif`, with hooks, submodules, Git LFS and symbolic links left out
and its size capped; motif writes each file out itself and checks every one
before reading any. Nothing in a theme is run: `neovim.lua` is parsed for its
plugin and colorscheme names only. The clone is removed when the command ends.

## Building

```sh
cargo build --release
```

`scripts/check.sh` runs the same checks as CI: formatting, clippy, tests and
`cargo deny`.

## License

MIT
