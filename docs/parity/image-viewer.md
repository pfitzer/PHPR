# Image viewer

Reference: PhpStorm's `Images` plugin (`platform-images`, 2026.3), ticket #423. Texts and action ids
are those of `ImagesBundle.properties` and `plugin.xml` of the installed PhpStorm.

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Opening | The file types `Image` (`png`, `jpg`, `jpeg`, `gif`, `bmp`, `ico`, `tif`, ...) and `SVG` open in the image editor tab | `png`, `jpg`, `jpeg`, `gif`, `bmp`, `webp`, `ico`, `tif` and `svg` open in a tab with the viewer; the file is not read as text and is never written |
| Info | `image.info`: `{w}x{h} {format} ({bits}-bit color) {size}`; SVG: `{w}x{h} SVG {size}` | `{w}x{h} {FORMAT} {size}` (`1800x900 PNG 186 KB`), without the color depth; SVG sizes come from `width`/`height` or `viewBox` |
| Initial zoom | Fits the window if the image is larger, else actual size | Same (`Fit` never enlarges) |
| `Images.Editor.ZoomIn` | Shortcut of `ExpandAll` | `Ctrl+NumPad +` / `Ctrl+=` (the keys of `ExpandRegion`) and the toolbar button |
| `Images.Editor.ZoomOut` | Shortcut of `CollapseAll` | `Ctrl+NumPad -` (the keys of `CollapseRegion`) and the toolbar button |
| `Images.Editor.ActualSize` | `Ctrl+NumPad /`, `Ctrl+/` | The same keys (those of `CommentByLineComment`) and the `1:1` button |
| `Images.Editor.FitZoomToWindow` | Toolbar button | Toolbar button |
| `Images.ToggleTransparencyChessboard` | Toolbar button, off by default | Toolbar button, off by default; squares of 8 px |
| Wheel | `Ctrl` + wheel zooms (`ide.images.wheel.zooming`) | Same |
| Larger than the window | Scrolls | Scrolls |
| Broken file | `error.broken.image.file.format` | The same text when the header cannot be read |

Zoom steps: 5 %, 10 %, 12.5 %, 25 %, 33 %, 50 %, 66 %, 75 %, 100 %, 150 %, 200 %, 300 %, 400 %,
600 %, 800 %, 1200 %, 1600 %.

## Not covered

- `Images.Editor.ToggleGrid`, the thumbnail view and the scientific mode (channels, binarize).
- The color depth in the info line, animated GIFs (the first frame is drawn), and the
  `Images.*` actions as menu entries: the zoom actions take the keys of the region actions of
  the text editor, there are no separate catalog entries yet.

## Other binary files

A file with a NUL byte in its first 8 KB (and no UTF-16 byte order mark) is not read as text. Its tab
says `Binary file (<size>): it cannot be shown as text.`; it is read-only and never written.
PhpStorm offers to open such a file with another program; PHPR does not yet.
