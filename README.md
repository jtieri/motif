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

opens a browser in the terminal over the Omarchy catalog, the themes that
come with Omarchy, tinted-theming's Base16 and Base24 schemes, and any theme
folders named. The selected theme is shown as a mockup of the desktop
wearing it, or its author's picture, over sections on what it is, its
colors and how readable they are, its official versions for other apps, its
wallpapers and notes from reading it; the terminal is retinted with it until
the browser ends. Enter imports the theme as `motif import` does, with the
wallpapers ticked in the browser. `motif browse --help` lists the keys.

Browsing fetches a catalog theme without its large wallpapers, downloading
the one the mockup is drawn over on its own and the others when asked for,
and reads the next themes in the list ahead. What it read is kept in
`~/.cache/motif`, so a theme seen before shows at once and is checked
against its repository in the background; the cache is kept under 512 MiB
by removing what was used longest ago. Omarchy's themes and the schemes are
fetched once and kept until `--refresh`.

## Building

```sh
cargo build --release
```

`scripts/check.sh` runs the same checks as CI: formatting, clippy, tests and
`cargo deny`.

## License

MIT
