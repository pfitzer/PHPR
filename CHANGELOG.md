# Changelog

All notable changes to PHPR, generated from the Conventional Commits with
[git-cliff](https://git-cliff.org). Versions follow [Semantic Versioning](https://semver.org);
see `docs/releasing.md`.

## [0.5.0-alpha.1] - 2026-12-20

### Features

- **ui:** Run icons for tests in the gutter, with Run and Debug ([#379](https://github.com/pfitzer/PHPR/issues/379))
- **ui:** PHPUnit and Pest run configurations and Run/Debug in the Project view ([#483](https://github.com/pfitzer/PHPR/issues/483))
- **ui:** Show Ignored, search, collapsing and the comparison diff in the test results ([#484](https://github.com/pfitzer/PHPR/issues/484))
- **project:** Lifecycle (run or exec) for Docker Compose interpreters ([#494](https://github.com/pfitzer/PHPR/issues/494))
- **project:** Add Tools | Composer and a bar above composer.json ([#354](https://github.com/pfitzer/PHPR/issues/354))
- **ui:** Add the Quality Tools settings pages for PHPStan and PHP_CodeSniffer ([#503](https://github.com/pfitzer/PHPR/issues/503))
- **ui:** Run PHPStan and PHP_CodeSniffer and show their findings as problems ([#504](https://github.com/pfitzer/PHPR/issues/504))
- **ui:** Add PHP CS Fixer as a quality tool ([#505](https://github.com/pfitzer/PHPR/issues/505))
- **ui:** Add the Composer settings page, Manage Dependencies, Init Composer and Show Log ([#501](https://github.com/pfitzer/PHPR/issues/501))
- **ui:** Add context actions (Alt+Enter), quick fixes and the extract shortcuts ([#349](https://github.com/pfitzer/PHPR/issues/349))
- **ui:** Show the database schema as a lazy tree in the Database tool window ([#413](https://github.com/pfitzer/PHPR/issues/413))
- **ui:** Add the table editor with paging, sorting, filter, editing and CSV export ([#414](https://github.com/pfitzer/PHPR/issues/414))
- **ui:** Add the SQL console with results, manual transactions and history ([#415](https://github.com/pfitzer/PHPR/issues/415))
- **db:** Offer databases of the project and Docker, reach WSL databases ([#416](https://github.com/pfitzer/PHPR/issues/416))
- **ui:** Choose the schemas of a data source on a Schemas tab ([#518](https://github.com/pfitzer/PHPR/issues/518))
- **ui:** Add browse buttons to the path fields of the Composer settings ([#517](https://github.com/pfitzer/PHPR/issues/517))
- **ui:** Show and copy the DDL of tables and views ([#519](https://github.com/pfitzer/PHPR/issues/519))
- **ui:** Drop, truncate and rename tables, views, columns and indexes ([#520](https://github.com/pfitzer/PHPR/issues/520))
- **ui:** Create tables, columns and indexes from the Database tool window ([#521](https://github.com/pfitzer/PHPR/issues/521))
- **ui:** Import and export table data, copy tables ([#522](https://github.com/pfitzer/PHPR/issues/522))
- **ui:** Add introspection levels and diagnostics for data sources ([#525](https://github.com/pfitzer/PHPR/issues/525))
- **ui:** Dump and restore databases with mysqldump, mysql and sqlite3 ([#526](https://github.com/pfitzer/PHPR/issues/526))
- **ui:** Compare the structure of two schemas ([#524](https://github.com/pfitzer/PHPR/issues/524))
- **ui:** Show the tables of a schema as a diagram ([#523](https://github.com/pfitzer/PHPR/issues/523))
- **ui:** Choose paths inside a container in the Composer settings ([#530](https://github.com/pfitzer/PHPR/issues/530))
- **ui:** Start the file and folder choosers in the project folder ([#497](https://github.com/pfitzer/PHPR/issues/497))
- **db:** Add an export dialog with format choice and SQL/JSON options ([#547](https://github.com/pfitzer/PHPR/issues/547))

### Bug fixes

- **ui:** Scroll the run configuration form, the Settings pages and CLI Interpreters ([#488](https://github.com/pfitzer/PHPR/issues/488))
- **ui:** Keep the stripe line out of this change ([#488](https://github.com/pfitzer/PHPR/issues/488))
- **ui:** Set the tool window stripes off with a line at their inner edge ([#490](https://github.com/pfitzer/PHPR/issues/490))
- **ui:** Add the root Test Results to the test tree to get back to the whole result ([#492](https://github.com/pfitzer/PHPR/issues/492))
- **ui:** Text fields of Settings, CLI Interpreters and New Worktree take the keyboard on a click ([#496](https://github.com/pfitzer/PHPR/issues/496))
- **lsp:** Resolve code actions that come without changes for Optimize Imports ([#349](https://github.com/pfitzer/PHPR/issues/349))
- **ui:** Paint console error output in the console error color ([#510](https://github.com/pfitzer/PHPR/issues/510))
- **db:** Compile parse_addresses only where WSL is asked ([#416](https://github.com/pfitzer/PHPR/issues/416))
- **project:** Start a busy program again after a short wait ([#540](https://github.com/pfitzer/PHPR/issues/540))
- **ui:** Show the declaration in Quick Documentation without a docblock ([#456](https://github.com/pfitzer/PHPR/issues/456))

### Documentation

- Add a GitHub Pages site with screenshots of the features ([#511](https://github.com/pfitzer/PHPR/issues/511))

### Maintenance

- **skills:** Add desktop-ui-design, adapted to PHPR ([#495](https://github.com/pfitzer/PHPR/issues/495))
- **project:** Accept a timeout of the real Docker as a named answer ([#545](https://github.com/pfitzer/PHPR/issues/545))
- **release:** 0.5.0-alpha.1 ([#549](https://github.com/pfitzer/PHPR/issues/549))
## [0.4.1-alpha.1] - 2026-12-19

### Features

- **vcs:** Choose the start point and copy .worktreeinclude in New Worktree ([#318](https://github.com/pfitzer/PHPR/issues/318))
- **ui:** Say when Xdebug is missing or does not connect in a container ([#459](https://github.com/pfitzer/PHPR/issues/459))
- **ui:** Offer Docker targets on the PHP interpreter page ([#458](https://github.com/pfitzer/PHPR/issues/458))
- **ui:** Named PHP interpreters with CLI Interpreters and remote dialogs ([#467](https://github.com/pfitzer/PHPR/issues/467))
- **project:** Compose files, variables and the PHP path for Docker interpreters ([#478](https://github.com/pfitzer/PHPR/issues/478))

### Bug fixes

- **project:** Do not panic on regex matches at the LF of a CRLF ([#442](https://github.com/pfitzer/PHPR/issues/442))
- **project:** Keep the file index updating under a constant event stream ([#446](https://github.com/pfitzer/PHPR/issues/446))
- **project:** Never overwrite a sibling in a case-only rename ([#445](https://github.com/pfitzer/PHPR/issues/445))
- **settings:** Keep settings.json on a read error and use unique temp names ([#447](https://github.com/pfitzer/PHPR/issues/447))
- **project:** Give .gitignore precedence over .git/info/exclude ([#448](https://github.com/pfitzer/PHPR/issues/448))
- **project:** Bound whole-word search only at word-character edges ([#443](https://github.com/pfitzer/PHPR/issues/443))
- **project:** Accept files with a file mask of only exclusions ([#444](https://github.com/pfitzer/PHPR/issues/444))
- **debug:** Listen on all interfaces for projects with a Docker target ([#460](https://github.com/pfitzer/PHPR/issues/460))
- **editor:** Do not panic when the editor is shorter than the scrollbar thumb ([#463](https://github.com/pfitzer/PHPR/issues/463))
- **ui:** Word the Xdebug hints, free the debug port in tests, document ([#459](https://github.com/pfitzer/PHPR/issues/459))

### Documentation

- **parity:** Record PhpStorm's CLI Interpreters dialog ([#458](https://github.com/pfitzer/PHPR/issues/458))
- **parity:** Fix the Docker path in the settings reference ([#458](https://github.com/pfitzer/PHPR/issues/458))

### Maintenance

- **ui:** Make the merge UI tests independent of the Git locale ([#465](https://github.com/pfitzer/PHPR/issues/465))
- **release:** 0.4.1-alpha.1 ([#481](https://github.com/pfitzer/PHPR/issues/481))
## [0.4.0-alpha.1] - 2026-12-18

### Features

- **db:** Add the phpr-db crate with connection tests for MariaDB, MySQL and SQLite ([#412](https://github.com/pfitzer/PHPR/issues/412))
- **ui:** Add data sources to the Database tool window ([#412](https://github.com/pfitzer/PHPR/issues/412))
- **ui:** Add the context menu to the Changes tree of the Commit window ([#410](https://github.com/pfitzer/PHPR/issues/410))
- **ui:** Show the window title in the integrated title bar ([#27](https://github.com/pfitzer/PHPR/issues/27))
- **ui:** Replace the header title with project and branch widgets ([#27](https://github.com/pfitzer/PHPR/issues/27))
- **ui:** Add the recent projects popup to the header project widget ([#420](https://github.com/pfitzer/PHPR/issues/420))
- **terminal:** Open URLs and file paths with Ctrl+Click ([#422](https://github.com/pfitzer/PHPR/issues/422))
- **ui:** Align the branch popup with PhpStorm's ([#421](https://github.com/pfitzer/PHPR/issues/421))
- **syntax:** Highlight HTML in JavaScript and TypeScript template literals ([#424](https://github.com/pfitzer/PHPR/issues/424))
- **editor:** Show images in an image viewer instead of raw bytes ([#423](https://github.com/pfitzer/PHPR/issues/423))
- **ui:** Select several files in the project tree and act on all of them ([#409](https://github.com/pfitzer/PHPR/issues/409))

### Bug fixes

- **project:** Do not pass an empty argument to wsl.exe ([#407](https://github.com/pfitzer/PHPR/issues/407))
- **terminal:** Map WSL paths without relying on Windows path prefixes ([#422](https://github.com/pfitzer/PHPR/issues/422))
- **ui:** Open a submenu to the left where the right edge has no room ([#433](https://github.com/pfitzer/PHPR/issues/433))
- **db:** Try every address of a host, IPv4 first, for MariaDB and MySQL ([#435](https://github.com/pfitzer/PHPR/issues/435))
- **ui:** Focus a field of the data source dialog with a click ([#436](https://github.com/pfitzer/PHPR/issues/436))

### Maintenance

- **release:** Add a Linux AppImage to the release packages ([#405](https://github.com/pfitzer/PHPR/issues/405))
- **release:** Use absolute paths in the AppImage smoke test ([#405](https://github.com/pfitzer/PHPR/issues/405))
- **release:** 0.4.0-alpha.1 ([#440](https://github.com/pfitzer/PHPR/issues/440))
## [0.3.0-alpha.1] - 2026-12-17

### Features

- **ui:** Run PHPUnit and Pest tests and show the results as a tree ([#353](https://github.com/pfitzer/PHPR/issues/353))
- **editor:** Add Reformat Code and Optimize Imports ([#347](https://github.com/pfitzer/PHPR/issues/347))
- **editor:** Add Quick Documentation and Parameter Info ([#348](https://github.com/pfitzer/PHPR/issues/348))
- **project:** Detect Docker services, containers and images ([#388](https://github.com/pfitzer/PHPR/issues/388))
- **project:** Run PHP in a Docker container with path mapping ([#389](https://github.com/pfitzer/PHPR/issues/389))
- **ui:** Add Docker as a target in the New Project dialog ([#390](https://github.com/pfitzer/PHPR/issues/390))
- **ui:** Add a Docker page to the Settings dialog ([#391](https://github.com/pfitzer/PHPR/issues/391))
- **terminal:** Open a shell in the container of a Docker project ([#392](https://github.com/pfitzer/PHPR/issues/392))
- **run:** Run, test and debug PHP in the container of a Docker project ([#393](https://github.com/pfitzer/PHPR/issues/393))

### Bug fixes

- **ui:** Import only what the Run view uses outside of tests ([#353](https://github.com/pfitzer/PHPR/issues/353))

### Documentation

- Bring the README up to date with what exists and what is missing ([#356](https://github.com/pfitzer/PHPR/issues/356))
- Restructure the README and add current screenshots ([#356](https://github.com/pfitzer/PHPR/issues/356))
- **adr:** Propose Docker projects with the code on the host ([#302](https://github.com/pfitzer/PHPR/issues/302))
- **adr:** Accept Docker projects ADR ([#302](https://github.com/pfitzer/PHPR/issues/302))
- **adr:** Record how Docker projects were built ([#302](https://github.com/pfitzer/PHPR/issues/302))

### Maintenance

- **project:** Test the run and the Xdebug start with a real PHP ([#383](https://github.com/pfitzer/PHPR/issues/383))
- Log out of Docker Hub before the jobs that pull images ([#381](https://github.com/pfitzer/PHPR/issues/381))
- Run cargo-deny from its binary, not from a container action ([#381](https://github.com/pfitzer/PHPR/issues/381))
- Give cargo-deny its config before the subcommand ([#381](https://github.com/pfitzer/PHPR/issues/381))
- **project:** Check the test runner against a real PHPUnit ([#353](https://github.com/pfitzer/PHPR/issues/353))
- **project:** Retry stand-in programs reported as busy ([#391](https://github.com/pfitzer/PHPR/issues/391))
- **ui:** Wait until the stand-in runner has written its arguments ([#396](https://github.com/pfitzer/PHPR/issues/396))
- **release:** 0.3.0-alpha.1 ([#403](https://github.com/pfitzer/PHPR/issues/403))
## [0.2.0-alpha.1] - 2026-12-16

### Features

- **vcs:** Commit parts of a file ([#168](https://github.com/pfitzer/PHPR/issues/168))
- **vcs:** Add the Stash tab and Stash Changes dialog ([#169](https://github.com/pfitzer/PHPR/issues/169))
- **project:** Choose where the code runs in the New Project dialog ([#88](https://github.com/pfitzer/PHPR/issues/88))
- **vcs:** Add the Worktrees tab of the Git tool window ([#176](https://github.com/pfitzer/PHPR/issues/176))
- **syntax:** Highlight JSON and XML ([#319](https://github.com/pfitzer/PHPR/issues/319))
- **ui:** Split the editor right and down into groups ([#160](https://github.com/pfitzer/PHPR/issues/160))
- **project:** Use the PHP interpreter of the WSL distribution ([#91](https://github.com/pfitzer/PHPR/issues/91))
- **vcs:** Draw the commit graph in the Git Log tab ([#204](https://github.com/pfitzer/PHPR/issues/204))
- **vcs:** Add the branch tree and filters to the Git Log tab ([#205](https://github.com/pfitzer/PHPR/issues/205))
- **ui:** Add the Settings dialog with Git, PHP and System Settings (#330, #334)
- **project:** Find PHP in Nix environments of WSL projects ([#329](https://github.com/pfitzer/PHPR/issues/329))
- **ui:** Restore the open tabs and editor groups of a project ([#324](https://github.com/pfitzer/PHPR/issues/324))
- **ui:** Add Unsplit, Unsplit All and Change Splitter Orientation ([#325](https://github.com/pfitzer/PHPR/issues/325))
- **ui:** Add Find Usages in the Find window ([#343](https://github.com/pfitzer/PHPR/issues/343))
- **ui:** Show PHP diagnostics in the editor and the Problems window ([#345](https://github.com/pfitzer/PHPR/issues/345))
- **ui:** Add Go to Class and Go to Symbol ([#344](https://github.com/pfitzer/PHPR/issues/344))
- **ui:** Add the Rename refactoring for PHP symbols ([#346](https://github.com/pfitzer/PHPR/issues/346))
- **ui:** Add Show Usages and Highlight Usages in File ([#343](https://github.com/pfitzer/PHPR/issues/343))
- **build:** Add a Linux package to the release pipeline ([#149](https://github.com/pfitzer/PHPR/issues/149))
- **ui:** Run PHP scripts with run configurations and a Run window ([#352](https://github.com/pfitzer/PHPR/issues/352))
- **ui:** Add a Browse button to the executable path fields in Settings ([#372](https://github.com/pfitzer/PHPR/issues/372))
- **ui:** Start run configurations with the debugger ([#369](https://github.com/pfitzer/PHPR/issues/369))
- **ui:** Add the run widget and the Edit Configurations dialog ([#368](https://github.com/pfitzer/PHPR/issues/368))

### Bug fixes

- **vcs:** Find the open worktree through git, not by comparing paths ([#176](https://github.com/pfitzer/PHPR/issues/176))
- **editor:** List the members after an arrow as PhpStorm does ([#96](https://github.com/pfitzer/PHPR/issues/96))
- **project:** Do not watch ignored directories for the file index ([#146](https://github.com/pfitzer/PHPR/issues/146))
- **vcs:** Give the Log details half the width and a divider ([#332](https://github.com/pfitzer/PHPR/issues/332))
- **ui:** Keep the search field of the Settings dialog one line high ([#357](https://github.com/pfitzer/PHPR/issues/357))
- **project:** Do not wait for children that hold the pipes of an ended script ([#352](https://github.com/pfitzer/PHPR/issues/352))
- **ui:** Do not hang on a launcher of Git Bash in Settings ([#372](https://github.com/pfitzer/PHPR/issues/372))

### Maintenance

- **vcs:** Set a git identity in the partial commit UI test ([#168](https://github.com/pfitzer/PHPR/issues/168))
- Merge main into feat/169-stash-tab ([#169](https://github.com/pfitzer/PHPR/issues/169))
- Merge main into feat/168-commit-parts-of-a-file ([#168](https://github.com/pfitzer/PHPR/issues/168))
- **ui:** Tell a new run from the one before by a count ([#352](https://github.com/pfitzer/PHPR/issues/352))
- **ui:** The list of run configurations ends with Edit Configurations ([#368](https://github.com/pfitzer/PHPR/issues/368))
- **release:** 0.2.0-alpha.1 ([#375](https://github.com/pfitzer/PHPR/issues/375))
## [0.1.1-alpha.1] - 2026-12-14

### Features

- **ui:** Add the Welcome screen and File | Close Project ([#40](https://github.com/pfitzer/PHPR/issues/40))
- **ui:** Align the Welcome screen with the PhpStorm layout ([#40](https://github.com/pfitzer/PHPR/issues/40))
- **ui:** Add File | Recent Projects and the reopen-on-startup setting ([#285](https://github.com/pfitzer/PHPR/issues/285))
- **ui:** Grey out missing recent projects and allow removing them ([#286](https://github.com/pfitzer/PHPR/issues/286))
- **ui:** Show the Git branch and the WSL distribution of recent projects ([#287](https://github.com/pfitzer/PHPR/issues/287))
- **vcs:** Add Clone Repository to the Welcome screen ([#288](https://github.com/pfitzer/PHPR/issues/288))

### Bug fixes

- **terminal:** Wait for a shell-built end marker in the clear-buffer test ([#280](https://github.com/pfitzer/PHPR/issues/280))
- **terminal:** Match the end marker after the prompt on its line ([#280](https://github.com/pfitzer/PHPR/issues/280))
- **app:** Hide the console window of Windows release builds ([#282](https://github.com/pfitzer/PHPR/issues/282))

### Documentation

- **parity:** Fix the UNC path in the Welcome screen notes ([#287](https://github.com/pfitzer/PHPR/issues/287))

### Maintenance

- **ui:** Give each variant of the tree-follows-tabs test its own folder ([#290](https://github.com/pfitzer/PHPR/issues/290))
- **ui:** Take the folder name of a UNC path only on Windows ([#287](https://github.com/pfitzer/PHPR/issues/287))
- **vcs:** Compare the cloned file without its line endings ([#288](https://github.com/pfitzer/PHPR/issues/288))
- **release:** Prepare 0.1.1-alpha.1 ([#296](https://github.com/pfitzer/PHPR/issues/296))
## [0.1.0-alpha.1] - 2026-12-13

### Features

- **editor:** Add text buffer core with multi-caret editing and undo/redo ([#4](https://github.com/pfitzer/PHPR/issues/4))
- **syntax:** Add incremental PHP highlighting via tree-sitter ([#7](https://github.com/pfitzer/PHPR/issues/7))
- **ui:** Add phpr-ui with PhpStorm themes and the main window skeleton ([#5](https://github.com/pfitzer/PHPR/issues/5))
- **keymap:** Add the action system and the PhpStorm default keymap ([#22](https://github.com/pfitzer/PHPR/issues/22))
- **ui:** Add the main menu with real menus and actions ([#23](https://github.com/pfitzer/PHPR/issues/23))
- **settings:** Add settings storage and window state persistence ([#24](https://github.com/pfitzer/PHPR/issues/24))
- **ui:** Add the tool window framework ([#25](https://github.com/pfitzer/PHPR/issues/25))
- **editor:** Render text in an editor view with a line number gutter ([#6](https://github.com/pfitzer/PHPR/issues/6))
- **project:** Add the project model and the Project tool window ([#8](https://github.com/pfitzer/PHPR/issues/8))
- **syntax:** Highlight in the editor through the syntax worker with a size limit ([#28](https://github.com/pfitzer/PHPR/issues/28))
- **project:** Open, save and reload files with encodings and external change detection ([#36](https://github.com/pfitzer/PHPR/issues/36))
- **project:** Add Go to File with a file index and a popup list ([#41](https://github.com/pfitzer/PHPR/issues/41))
- **project:** Add Find in Files and Replace in Files with a results tool window ([#43](https://github.com/pfitzer/PHPR/issues/43))
- **lsp:** Add the phpr-lsp crate with an LSP client ([#65](https://github.com/pfitzer/PHPR/issues/65))
- **lsp:** Bundle the pinned phpantom_lsp backend with audit and notices ([#66](https://github.com/pfitzer/PHPR/issues/66))
- **ui:** Add Go to Declaration or Usages through the language server ([#67](https://github.com/pfitzer/PHPR/issues/67))
- **ui:** Show that Go to Declaration waits for the language server ([#77](https://github.com/pfitzer/PHPR/issues/77))
- **ui:** Add basic code completion through the language server ([#68](https://github.com/pfitzer/PHPR/issues/68))
- **ui:** Add tab switching, pinning, reordering and the switcher ([#37](https://github.com/pfitzer/PHPR/issues/37))
- **editor:** Match PhpStorm caret movement and add Extend Selection ([#29](https://github.com/pfitzer/PHPR/issues/29))
- **editor:** Add line and block editing actions ([#31](https://github.com/pfitzer/PHPR/issues/31))
- **editor:** Add auto-indent and smart typing for PHP ([#33](https://github.com/pfitzer/PHPR/issues/33))
- **ui:** Add icons for tool windows and file types ([#26](https://github.com/pfitzer/PHPR/issues/26))
- **editor:** Add mouse and keyboard multi-caret input ([#30](https://github.com/pfitzer/PHPR/issues/30))
- **editor:** Add clipboard history and line-wise paste ([#32](https://github.com/pfitzer/PHPR/issues/32))
- **editor:** Add Find and Replace in the current file ([#35](https://github.com/pfitzer/PHPR/issues/35))
- **editor:** Add Go to Line, navigation history and bookmarks ([#44](https://github.com/pfitzer/PHPR/issues/44))
- **editor:** Add indent guides, whitespace marks, margin and brace match ([#38](https://github.com/pfitzer/PHPR/issues/38))
- **editor:** Add code folding ([#34](https://github.com/pfitzer/PHPR/issues/34))
- **editor:** Expose the editor to assistive technology ([#39](https://github.com/pfitzer/PHPR/issues/39))
- **editor:** Add soft wrap ([#38](https://github.com/pfitzer/PHPR/issues/38))
- **editor:** Add error stripe and tree-based bracket matching ([#38](https://github.com/pfitzer/PHPR/issues/38))
- **app:** Write logs to a file and log panics ([#19](https://github.com/pfitzer/PHPR/issues/19))
- **ui:** Add Search Everywhere and Find Action ([#42](https://github.com/pfitzer/PHPR/issues/42))
- **project:** Detect WSL projects and translate paths ([#85](https://github.com/pfitzer/PHPR/issues/85))
- **lsp:** Run the language server inside WSL for WSL projects ([#87](https://github.com/pfitzer/PHPR/issues/87))
- **project:** Watch files inside WSL ([#89](https://github.com/pfitzer/PHPR/issues/89))
- **ui:** Add the Terminal tool window, starting in the project directory (#135, #90)
- **ui:** Add tabs to the Terminal tool window ([#136](https://github.com/pfitzer/PHPR/issues/136))
- **ui:** Choose the shell of a new terminal tab ([#137](https://github.com/pfitzer/PHPR/issues/137))
- **vcs:** Run the git of the code's system and read the status ([#125](https://github.com/pfitzer/PHPR/issues/125))
- **ui:** Ask whether to trust a project before opening it ([#161](https://github.com/pfitzer/PHPR/issues/161))
- **ui:** Color files by Git status and show the branch ([#126](https://github.com/pfitzer/PHPR/issues/126))
- **editor:** Mark changed lines in the gutter and roll them back ([#127](https://github.com/pfitzer/PHPR/issues/127))
- **editor:** Make change markers easier to see and mark white space changes ([#127](https://github.com/pfitzer/PHPR/issues/127))
- **ui:** Add the Commit tool window ([#128](https://github.com/pfitzer/PHPR/issues/128))
- **ui:** Amend commits and push through a push window ([#167](https://github.com/pfitzer/PHPR/issues/167))
- **ui:** Show git commands and hook output in a Console tab ([#174](https://github.com/pfitzer/PHPR/issues/174))
- **ui:** Show the diff of a changed file ([#166](https://github.com/pfitzer/PHPR/issues/166))
- **ui:** Add the context menu of the Project view ([#152](https://github.com/pfitzer/PHPR/issues/152))
- **ui:** Create files and folders in the Project view ([#153](https://github.com/pfitzer/PHPR/issues/153))
- **ui:** Delete files and folders in the Project view ([#154](https://github.com/pfitzer/PHPR/issues/154))
- **vcs:** Show the history of a file and annotate it with Git blame ([#129](https://github.com/pfitzer/PHPR/issues/129))
- **vcs:** Switch, create, rename and delete branches from a popup ([#190](https://github.com/pfitzer/PHPR/issues/190))
- **vcs:** Fetch, pull and update the project with incoming and outgoing counts ([#191](https://github.com/pfitzer/PHPR/issues/191))
- **ui:** Choose from recent commit messages in the Commit window ([#195](https://github.com/pfitzer/PHPR/issues/195))
- **vcs:** Merge and rebase branches, continue or abort from the popup ([#192](https://github.com/pfitzer/PHPR/issues/192))
- **vcs:** Resolve merge conflicts with Accept Yours, Accept Theirs and a merge tab ([#193](https://github.com/pfitzer/PHPR/issues/193))
- **ui:** Resolve conflicts in a three-column merge dialog ([#193](https://github.com/pfitzer/PHPR/issues/193))
- **ui:** Match the merge dialog to PhpStorm with branch names, line numbers and ignore buttons ([#193](https://github.com/pfitzer/PHPR/issues/193))
- **ui:** Show the base and a toolbar in the merge dialog ([#193](https://github.com/pfitzer/PHPR/issues/193))
- **vcs:** Roll back files from the Commit window ([#194](https://github.com/pfitzer/PHPR/issues/194))
- **vcs:** Add the Log tab with commits, changes and annotation links ([#175](https://github.com/pfitzer/PHPR/issues/175))
- **syntax:** Highlight JavaScript, TypeScript, HTML, CSS and YAML ([#182](https://github.com/pfitzer/PHPR/issues/182))
- **lsp:** Run one language server per language ([#214](https://github.com/pfitzer/PHPR/issues/214))
- **lsp:** Add the TypeScript 7 backend for JavaScript and TypeScript ([#215](https://github.com/pfitzer/PHPR/issues/215))
- **syntax:** Complete HTML and CSS from static data ([#216](https://github.com/pfitzer/PHPR/issues/216))
- **syntax:** Fold and report syntax errors in JS, TS, HTML, CSS and YAML ([#211](https://github.com/pfitzer/PHPR/issues/211))
- **lsp:** Install the bundled TypeScript server into WSL distributions ([#218](https://github.com/pfitzer/PHPR/issues/218))
- **syntax:** Highlight SCSS and Less ([#208](https://github.com/pfitzer/PHPR/issues/208))
- **syntax:** Highlight Twig templates ([#210](https://github.com/pfitzer/PHPR/issues/210))
- **debug:** Add the DBGp client crate phpr-debug ([#187](https://github.com/pfitzer/PHPR/issues/187))
- **debug:** Set breakpoints and listen for Xdebug connections ([#187](https://github.com/pfitzer/PHPR/issues/187))
- **debug:** Step through code in a Debug tool window ([#188](https://github.com/pfitzer/PHPR/issues/188))
- **debug:** Evaluate expressions in a stopped session ([#189](https://github.com/pfitzer/PHPR/issues/189))
- **debug:** Evaluate expressions, watch them and show values on hover ([#189](https://github.com/pfitzer/PHPR/issues/189))
- **debug:** Show superglobals and color the values in the Debug window ([#246](https://github.com/pfitzer/PHPR/issues/246))
- **debug:** Ask about incoming debug connections and save path mappings ([#243](https://github.com/pfitzer/PHPR/issues/243))
- **debug:** Add an evaluate bar and tree watches to the Debug window ([#248](https://github.com/pfitzer/PHPR/issues/248))
- **ui:** Add Linux desktop integration ([#147](https://github.com/pfitzer/PHPR/issues/147))
- **terminal:** Add the context menu and clipboard actions ([#256](https://github.com/pfitzer/PHPR/issues/256))
- **terminal:** Add a scrollbar and the wheel in full screen programs ([#257](https://github.com/pfitzer/PHPR/issues/257))
- **editor:** Add the context menu of editor tabs ([#157](https://github.com/pfitzer/PHPR/issues/157))
- **project:** Rename and move files and folders in the Project view ([#155](https://github.com/pfitzer/PHPR/issues/155))
- **project:** Cut, copy and paste files and copy paths in the Project view ([#156](https://github.com/pfitzer/PHPR/issues/156))
- **project:** Add the behavior options and the preview tab of the Project view ([#159](https://github.com/pfitzer/PHPR/issues/159))
- **project:** Add the header buttons and the options menu of the Project view ([#158](https://github.com/pfitzer/PHPR/issues/158))
- **vcs:** Make the result of the merge dialog an editor ([#202](https://github.com/pfitzer/PHPR/issues/202))

### Bug fixes

- **syntax:** Use IntelliJ Light scheme colors for the Light theme ([#5](https://github.com/pfitzer/PHPR/issues/5))
- **editor:** Measure the column width with the advance of 0, not its ink ([#72](https://github.com/pfitzer/PHPR/issues/72))
- **lsp:** Keep the host of UNC paths in file URIs ([#75](https://github.com/pfitzer/PHPR/issues/75))
- **ui:** Add the use import the server leaves out on completion ([#81](https://github.com/pfitzer/PHPR/issues/81))
- **lsp:** Do not block the UI while the language server stops ([#95](https://github.com/pfitzer/PHPR/issues/95))
- **ui:** Keep submenus open while the mouse is on its way ([#122](https://github.com/pfitzer/PHPR/issues/122))
- **ui:** Add window controls where the system draws no title bar ([#140](https://github.com/pfitzer/PHPR/issues/140))
- **ui:** Keep the window buttons visible with a minimum window size ([#140](https://github.com/pfitzer/PHPR/issues/140))
- **ui:** Show a white close icon on Windows and test the header decision ([#140](https://github.com/pfitzer/PHPR/issues/140))
- **ui:** Pin the window buttons to the right edge of the header ([#140](https://github.com/pfitzer/PHPR/issues/140))
- **vcs:** Run commits in WSL with the environment of the user's shell ([#171](https://github.com/pfitzer/PHPR/issues/171))
- **ui:** Let tool windows grow and span the full width at the bottom ([#142](https://github.com/pfitzer/PHPR/issues/142))
- **debug:** Use icons that tell Step Over from Step Into ([#188](https://github.com/pfitzer/PHPR/issues/188))
- **project:** Ignore access events in file watchers ([#145](https://github.com/pfitzer/PHPR/issues/145))
- **ui:** Give the desktop entry a comment of its own ([#147](https://github.com/pfitzer/PHPR/issues/147))
- **vcs:** List the files of merge commits in the push dialog ([#258](https://github.com/pfitzer/PHPR/issues/258))
- **ui:** Wait for the resolved file before committing the merge in the UI test ([#255](https://github.com/pfitzer/PHPR/issues/255))
- **vcs:** Re-read the Git status right after a conflict is resolved ([#261](https://github.com/pfitzer/PHPR/issues/261))
- **ui:** Make the terminal UI tests independent of the shell prompt ([#144](https://github.com/pfitzer/PHPR/issues/144))
- **ui:** Stop logging invalid window handle errors when the window closes ([#120](https://github.com/pfitzer/PHPR/issues/120))
- **project:** Switch the preview tab off by default like the IntelliJ IDEs ([#159](https://github.com/pfitzer/PHPR/issues/159))

### Documentation

- **adr:** Propose UI toolkit decision ([#1](https://github.com/pfitzer/PHPR/issues/1))
- **adr:** Add GPUI and iced spike results ([#1](https://github.com/pfitzer/PHPR/issues/1))
- **adr:** Accept ADR 0001 UI toolkit decision ([#1](https://github.com/pfitzer/PHPR/issues/1))
- Add LICENSE, README, community files and third-party notices ([#18](https://github.com/pfitzer/PHPR/issues/18))
- **adr:** Propose the PHP intelligence strategy with measurements ([#45](https://github.com/pfitzer/PHPR/issues/45))
- **adr:** Accept the PHP intelligence strategy ([#45](https://github.com/pfitzer/PHPR/issues/45))
- **adr:** Propose running WSL projects inside the distribution ([#83](https://github.com/pfitzer/PHPR/issues/83))
- **adr:** Use the interpreter of the distribution, leave environment managers out ([#83](https://github.com/pfitzer/PHPR/issues/83))
- **adr:** Describe choosing where the code runs and the distribution shell ([#83](https://github.com/pfitzer/PHPR/issues/83))
- **adr:** Accept ADR 0003 ([#83](https://github.com/pfitzer/PHPR/issues/83))
- **lsp:** Record the PhpStorm comparison of the fixture questions ([#69](https://github.com/pfitzer/PHPR/issues/69))
- Note that CI is disabled until a self-hosted runner exists ([#98](https://github.com/pfitzer/PHPR/issues/98))
- Update the README and its screenshots ([#94](https://github.com/pfitzer/PHPR/issues/94))
- Describe the new editor features in the README ([#113](https://github.com/pfitzer/PHPR/issues/113))
- Propose the git command line as Git backend (ADR 0004, #46)
- Require the git of the system the code lies on (ADR 0004, #46)
- Accept ADR 0004 ([#46](https://github.com/pfitzer/PHPR/issues/46))
- Write the UNC paths with both backslashes ([#85](https://github.com/pfitzer/PHPR/issues/85))
- Propose alacritty_terminal and portable-pty for the terminal (ADR 0005, #134)
- Accept ADR 0005 ([#134](https://github.com/pfitzer/PHPR/issues/134))
- **adr:** Propose language intelligence for JS, TS, HTML, CSS and YAML ([#183](https://github.com/pfitzer/PHPR/issues/183))
- **adr:** Accept ADR 0006 ([#183](https://github.com/pfitzer/PHPR/issues/183))
- Prepare the docs and screenshots for a public repository ([#227](https://github.com/pfitzer/PHPR/issues/227))
- Review the JetBrains and PhpStorm references ([#228](https://github.com/pfitzer/PHPR/issues/228))
- State that AI-assisted contributions are welcome ([#236](https://github.com/pfitzer/PHPR/issues/236))
- Add status badges to the README ([#238](https://github.com/pfitzer/PHPR/issues/238))
- CI is enabled and main is protected ([#229](https://github.com/pfitzer/PHPR/issues/229))
- **debug:** Propose an own DBGp client for Xdebug ([#186](https://github.com/pfitzer/PHPR/issues/186))
- **debug:** Record the Xdebug runs on Windows and in WSL ([#187](https://github.com/pfitzer/PHPR/issues/187))

### Maintenance

- Add project scaffolding, CLAUDE.md and workflow skills
- **build:** Set up Cargo workspace and project structure ([#2](https://github.com/pfitzer/PHPR/issues/2))
- Add GitHub Actions pipeline, cargo-deny and templates ([#3](https://github.com/pfitzer/PHPR/issues/3))
- Drop macOS from the build matrix ([#3](https://github.com/pfitzer/PHPR/issues/3))
- **editor:** Benchmark editor performance on GPUI and record results ([#11](https://github.com/pfitzer/PHPR/issues/11))
- **deny:** Allow 0BSD, BSL-1.0 and MPL-2.0 exceptions for the GPUI stack ([#5](https://github.com/pfitzer/PHPR/issues/5))
- Install GPUI system libraries on Linux and update docs ([#5](https://github.com/pfitzer/PHPR/issues/5))
- Raise the MSRV to 1.92 ([#5](https://github.com/pfitzer/PHPR/issues/5))
- **deny:** Allow MPL-2.0 for all dependencies ([#5](https://github.com/pfitzer/PHPR/issues/5))
- Raise the MSRV to 1.93 ([#5](https://github.com/pfitzer/PHPR/issues/5))
- Follow the current stable Rust instead of an MSRV job ([#5](https://github.com/pfitzer/PHPR/issues/5))
- Only verify that the third-party notices can be generated ([#18](https://github.com/pfitzer/PHPR/issues/18))
- Make the backend scripts executable and fix the deny config path ([#66](https://github.com/pfitzer/PHPR/issues/66))
- Build the backend outside the cargo target cache ([#67](https://github.com/pfitzer/PHPR/issues/67))
- **lsp:** Evaluate the backend on generics, PHPDoc, traits, magic and vendor ([#69](https://github.com/pfitzer/PHPR/issues/69))
- Run on Linux only ([#98](https://github.com/pfitzer/PHPR/issues/98))
- **ui:** Add headless UI tests and a screenshot comparison ([#20](https://github.com/pfitzer/PHPR/issues/20))
- **lsp:** Add a static Linux backend for WSL and its installation ([#86](https://github.com/pfitzer/PHPR/issues/86))
- **ui:** Update the reference screenshots for the window header ([#140](https://github.com/pfitzer/PHPR/issues/140))
- **infra:** Add a secret scan of the git history ([#226](https://github.com/pfitzer/PHPR/issues/226))
- Prepare CI for GitHub-hosted runners and a protected main ([#229](https://github.com/pfitzer/PHPR/issues/229))
- Fix the first run on the hosted runners ([#229](https://github.com/pfitzer/PHPR/issues/229))
- Make the tests independent of the git configuration of the runner ([#229](https://github.com/pfitzer/PHPR/issues/229))
- **deps:** Bump serde_json to 1.0.157 ([#145](https://github.com/pfitzer/PHPR/issues/145))
- Move checkout and cache actions to Node.js 24 ([#253](https://github.com/pfitzer/PHPR/issues/253))
- **ui:** Use absolute paths of the platform in the data_home test ([#147](https://github.com/pfitzer/PHPR/issues/147))
- **deps:** Replace the yanked serde 1.0.229 ([#263](https://github.com/pfitzer/PHPR/issues/263))
- **deps:** Replace the yanked serde 1.0.229 in backend/ ([#263](https://github.com/pfitzer/PHPR/issues/263))
- **terminal:** Wait for the end of the output before scrolling ([#256](https://github.com/pfitzer/PHPR/issues/256))
- **release:** Add the release pipeline with a Windows installer ([#21](https://github.com/pfitzer/PHPR/issues/21))
- **release:** Make the release scripts executable ([#21](https://github.com/pfitzer/PHPR/issues/21))
- **release:** Install the MSI per user without administrator rights ([#278](https://github.com/pfitzer/PHPR/issues/278))
- **release:** Prepare 0.1.0-alpha.1 ([#231](https://github.com/pfitzer/PHPR/issues/231))
[0.5.0-alpha.1]: https://github.com/pfitzer/PHPR/compare/v0.4.1-alpha.1...v0.5.0-alpha.1
[0.4.1-alpha.1]: https://github.com/pfitzer/PHPR/compare/v0.4.0-alpha.1...v0.4.1-alpha.1
[0.4.0-alpha.1]: https://github.com/pfitzer/PHPR/compare/v0.3.0-alpha.1...v0.4.0-alpha.1
[0.3.0-alpha.1]: https://github.com/pfitzer/PHPR/compare/v0.2.0-alpha.1...v0.3.0-alpha.1
[0.2.0-alpha.1]: https://github.com/pfitzer/PHPR/compare/v0.1.1-alpha.1...v0.2.0-alpha.1
[0.1.1-alpha.1]: https://github.com/pfitzer/PHPR/compare/v0.1.0-alpha.1...v0.1.1-alpha.1
[0.1.0-alpha.1]: https://github.com/pfitzer/PHPR/releases/tag/v0.1.0-alpha.1

