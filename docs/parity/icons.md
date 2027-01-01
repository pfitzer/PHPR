# Icons

PhpStorm shows an icon on every tool window stripe button and in front of files in the Project
tree and the editor tabs. The JetBrains icons are proprietary and are not used. PHPR uses
[Lucide](https://lucide.dev) 1.43.0 as bundled with `gpui-kit-assets`, embedded as SVG and tinted
for the theme. Only the icons listed here are PHPR's selection; the widget library embeds its own
default set.

License of every icon below: ISC (Lucide); icons derived from Feather are MIT. Both texts are in
`docs/notices/LICENSE-LUCIDE` and the notice is in `THIRD_PARTY_NOTICES.md`.

| Used for                  | Lucide icon             | Tint (Darcula / Light) |
|---------------------------|-------------------------|------------------------|
| Project tool window       | `folder`                | text color             |
| Commit tool window        | `git-commit-horizontal` | text color             |
| Structure tool window     | `list-tree`             | text color             |
| Terminal tool window      | `square-terminal`       | text color             |
| Find tool window          | `search`                | text color             |
| Problems tool window      | `circle-alert`          | text color             |
| Git tool window           | `git-branch`            | text color             |
| Commit message history    | `rotate-ccw-clock`      | text color             |
| Database tool window      | `database`              | text color             |
| Notifications tool window | `bell`                  | text color             |
| Debug tool window         | `bug`                   | text color             |
| Debug: Resume / Stop      | `play` / `square`       | text color             |
| Debug: Step Over, Into, Out | `redo-dot`, `arrow-down-to-dot`, `arrow-up-from-dot` | text color |
| Debug: Run to Cursor, Execution Point | `arrow-right-to-line`, `crosshair` | text color |
| Window minimize / close   | `minus` / `x`           | menu bar text          |
| Window maximize / restore | `square` / `copy`       | menu bar text          |
| Tree expanded / collapsed | `chevron-down` / `chevron-right` | muted         |
| Project view `Expand Selected`, `Collapse All`, `⋮` options menu | `chevrons-up-down`, `chevrons-down-up`, `ellipsis-vertical` | foreground |
| Folder                    | `folder`                | `#AFB1B3` / `#6E6E6E`  |
| PHP                       | `file-code`             | `#B09CE0` / `#664DA8`  |
| HTML                      | `code-xml`              | `#E88D67` / `#C25A2B`  |
| CSS, SCSS, Less           | `hash`                  | `#56A8F5` / `#1F6FC4`  |
| JavaScript                | `file-braces`           | `#E0C24C` / `#967A00`  |
| TypeScript                | `file-braces`           | `#4A9CE6` / `#206FB8`  |
| JSON                      | `braces`                | `#C9A26D` / `#8A6428`  |
| Lock files (`*.lock`, `package-lock.json`, ...) | `file-lock` | `#C9A26D` / `#8A6428` |
| YAML, ini, toml, conf, `Caddyfile`, `.editorconfig` | `file-cog` | `#B3B8A1` / `#747A5C` |
| XML (`.xml`, `.xsd`, `.xml.dist`, ...) | `file-code` | `#79B8A5` / `#2F7F6B` |
| SQL                       | `database`              | `#D08AC0` / `#9A4E8A`  |
| Docker (`Dockerfile`, `docker-compose.*`, `.dockerignore`) | `container` | `#409EE6` / `#186CB8` |
| Git (`.gitignore`, `.gitattributes`, ...) | `git-branch` | `#E06C55` / `#B83A25` |
| `.env`, `.env.*`          | `file-key`              | `#D4B05A` / `#8F7320`  |
| Images (png, jpg, gif, svg, webp, ico, ...) | `file-image` | `#94C46C` / `#528A2E` |
| Shell scripts             | `file-terminal`         | `#88C078` / `#488A3C`  |
| Archives, `.phar`         | `file-archive`          | `#C28B5C` / `#855520`  |
| Markdown                  | `file-text`             | `#6AAB73` / `#3B7D45`  |
| Other files               | `file`                  | `#AFB1B3` / `#6E6E6E`  |

Git console toolbar: `text-wrap`, `arrow-down-to-line`, `trash`.

Branch popup: `star` (favorite), `tag` (checked out branch), `plus` (`New Branch...`),
`chevrons-down-up` (fold all groups). Image viewer toolbar: `grid-2x2` (transparency chessboard),
`zoom-in`, `zoom-out`, `scan` (fit to window).

Stripe icons are 20 px, tree and tab icons 16 px. In the tree, a focused selection tints the icon
like its text and ignored files are greyed out.

The application icon (dock, application switcher, desktop entry) is PHPR's own artwork, not a
Lucide icon; see [desktop-entry.md](desktop-entry.md#icon).

## Known deviations

- Shapes and colors are not those of PhpStorm.
- No icons per PHP element (class, interface, trait) or per special file (`composer.json`,
  `.gitignore`), and no icons in menus, popups or Go to File.
- No tooltips on stripe buttons yet.
