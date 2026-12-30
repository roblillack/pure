# Themes

Put the name of a theme in `~/.config/pure/config.toml` to use it:

```toml
theme = "gruvbox"
```

To try one first, use its file as the configuration for once:

```bash
pure --config themes/gruvbox.toml notes.md
```

The text and the background of documents are those of your terminal, so use the same theme
there. Every theme works on both dark and light terminals, and Pure picks the right colors,
or those for the `background` you configure. Some colors differ a little from the original
theme, where text would be hard to read otherwise.

All of them are built in. How to make your own is in the [README](../README.md#colors).

The pictures are taken by `cargo run --release --example demo --features recorder -- themes`.

## Default

`theme = "default"`, which is what Pure uses if nothing is configured. It mostly uses the
16 colors of the terminal, so it follows the palette you have set up there.

| | |
| --- | --- |
| ![A document in the Default theme on a dark terminal](themes/default-dark-document.png) | ![A menu in the Default theme on a dark terminal](themes/default-dark-menu.png) |
| ![A document in the Default theme on a light terminal](themes/default-light-document.png) | ![A menu in the Default theme on a light terminal](themes/default-light-menu.png) |

## Mono

`theme = "mono"`, which uses no color at all, just reverse video, bold, dimmed, and
underlined text, and plain ASCII for the lines in documents. It is always used if the
[`NO_COLOR`](https://no-color.org) environment variable is set, or with `--no-color`.

| | |
| --- | --- |
| ![A document in the Mono theme on a dark terminal](themes/mono-dark-document.png) | ![A menu in the Mono theme on a dark terminal](themes/mono-dark-menu.png) |
| ![A document in the Mono theme on a light terminal](themes/mono-light-document.png) | ![A menu in the Mono theme on a light terminal](themes/mono-light-menu.png) |

## Catppuccin

`theme = "catppuccin"`

| | |
| --- | --- |
| ![A document in the Catppuccin theme on a dark terminal](themes/catppuccin-dark-document.png) | ![A menu in the Catppuccin theme on a dark terminal](themes/catppuccin-dark-menu.png) |
| ![A document in the Catppuccin theme on a light terminal](themes/catppuccin-light-document.png) | ![A menu in the Catppuccin theme on a light terminal](themes/catppuccin-light-menu.png) |

## Dracula

`theme = "dracula"`

| | |
| --- | --- |
| ![A document in the Dracula theme on a dark terminal](themes/dracula-dark-document.png) | ![A menu in the Dracula theme on a dark terminal](themes/dracula-dark-menu.png) |
| ![A document in the Dracula theme on a light terminal](themes/dracula-light-document.png) | ![A menu in the Dracula theme on a light terminal](themes/dracula-light-menu.png) |

## Gruvbox

`theme = "gruvbox"`

| | |
| --- | --- |
| ![A document in the Gruvbox theme on a dark terminal](themes/gruvbox-dark-document.png) | ![A menu in the Gruvbox theme on a dark terminal](themes/gruvbox-dark-menu.png) |
| ![A document in the Gruvbox theme on a light terminal](themes/gruvbox-light-document.png) | ![A menu in the Gruvbox theme on a light terminal](themes/gruvbox-light-menu.png) |

## Nord

`theme = "nord"`

| | |
| --- | --- |
| ![A document in the Nord theme on a dark terminal](themes/nord-dark-document.png) | ![A menu in the Nord theme on a dark terminal](themes/nord-dark-menu.png) |
| ![A document in the Nord theme on a light terminal](themes/nord-light-document.png) | ![A menu in the Nord theme on a light terminal](themes/nord-light-menu.png) |

## Solarized

`theme = "solarized"`

| | |
| --- | --- |
| ![A document in the Solarized theme on a dark terminal](themes/solarized-dark-document.png) | ![A menu in the Solarized theme on a dark terminal](themes/solarized-dark-menu.png) |
| ![A document in the Solarized theme on a light terminal](themes/solarized-light-document.png) | ![A menu in the Solarized theme on a light terminal](themes/solarized-light-menu.png) |

## Tokyo Night

`theme = "tokyo-night"`

| | |
| --- | --- |
| ![A document in the Tokyo Night theme on a dark terminal](themes/tokyo-night-dark-document.png) | ![A menu in the Tokyo Night theme on a dark terminal](themes/tokyo-night-dark-menu.png) |
| ![A document in the Tokyo Night theme on a light terminal](themes/tokyo-night-light-document.png) | ![A menu in the Tokyo Night theme on a light terminal](themes/tokyo-night-light-menu.png) |
