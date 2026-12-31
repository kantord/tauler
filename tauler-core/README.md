# tauler-core

The part of [tauler](https://crates.io/crates/tauler) that draws nothing: the built-in UI
components, the theme layer, and the walk over the tree a layout file returns.

This crate exists to support tauler. It is published because tauler depends on it, and it is
unlikely to be useful on its own.

Documentation: <https://kantord.github.io/tauler/>

## Credits

Theme colors come from these projects, and icon names from Nerd Fonts. Their licenses are
included.

| What | From | License |
|---|---|---|
| `tokyonight-*` colors | [tokyonight.nvim](https://github.com/folke/tokyonight.nvim) | [Apache-2.0](src/themes/tokyonight-night/LICENSE) |
| `catppuccin-*` colors | [catppuccin/nvim](https://github.com/catppuccin/nvim) | [MIT](src/themes/catppuccin-mocha/LICENSE.md) |
| `rose-pine*` colors | [rose-pine/neovim](https://github.com/rose-pine/neovim) | [MIT](src/themes/rose-pine/LICENSE) |
| `kanagawa-*` colors | [kanagawa.nvim](https://github.com/rebelot/kanagawa.nvim) | [MIT](src/themes/kanagawa-wave/LICENSE) |
| `everforest-dark` colors | [everforest](https://github.com/sainnhe/everforest) | [MIT](src/themes/everforest-dark/LICENSE) |
| `gruvbox-material-dark` colors | [gruvbox-material](https://github.com/sainnhe/gruvbox-material) | [MIT](src/themes/gruvbox-material-dark/LICENSE) |
| Icon names | [Nerd Fonts](https://github.com/ryanoasis/nerd-fonts) | [MIT](src/ui/components/icon/vendor/nerd-fonts/LICENSE) |
| Default theme colors, and the styles some components started from | [shadcn/ui](https://github.com/shadcn-ui/ui) | [MIT](src/ui/components/LICENSE-shadcn-ui) |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
