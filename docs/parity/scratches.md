# Scratch files and the `Scratches and Consoles` node

Reference: PhpStorm 2026.3 (`ActionsBundle`: `NewScratchFile` "New Scratch File", "Create a new
scratch file with the chosen language"; default keymap `Ctrl+Alt+Shift+Insert`). Ticket #472.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Node | `Scratches and Consoles` at the end of the Project tree, closed at first | same |
| Children | `Scratches` (the scratch files) and the consoles | `Scratches` and, once there is one, `Consoles` (no consoles are stored yet) |
| `New Scratch File` | `File | New | Scratch File`, `Ctrl+Alt+Shift+Insert`: a list of languages, then the file opens | same: a searchable list (PHP, Plain text, HTML, JavaScript, TypeScript, JSON, CSS, Markdown, XML, YAML, SQL) |
| File name | `scratch.php`, `scratch_1.php`, ... | same |
| Content | A new PHP scratch file starts with `<?php` | `<?php` and an empty line |
| Storage | The scratch folder of the IDE configuration | `scratches-and-consoles/scratches/` next to `settings.json` |

Deviations: the list does not remember the last choice or show the most recent languages first;
files that change on disk outside of PHPR show up after `Reload from Disk` or the next change
made from the tree (the scratch folder is not watched). The node needs an open project.
