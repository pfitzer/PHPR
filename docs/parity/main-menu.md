# Main menu

Reference for the menu bar (ticket #23). Builds on the action system, see [keymap.md](keymap.md).

## Source

- **Structure:** PhpStorm 2026.3, `lib/intellij.platform.ide.impl.jar` -> `idea/PlatformActions.xml`
  (`FileMenu`, `EditMenu`, `ViewMenu`, `GoToMenu`, `WindowMenu`, `HelpMenu`), `idea/LangActions.xml`
  (`CodeMenu`, `RefactoringMenu`, `ToolsMenu`), `idea/ExecutionActions.xml` (`RunMenu`).
- **Texts and mnemonics:** `messages/ActionsBundle.properties` (`group.<id>.text`, `action.<id>.text`, `_` marks
  the mnemonic).
- **Shortcuts:** `keymaps/$default.xml` (see keymap.md).
- **Colors:** `themes/darcula.theme.json` and `themes/intellijlaf.theme.json` (`Popup.background`,
  `Popup.borderColor`, `Menu.separatorColor`, `MenuItem.acceleratorForeground`, `MenuItem.disabledForeground`,
  `MenuItem.selectionBackground`/`Foreground`), dimensions `PopupMenu.borderCornerRadius` 8,
  `PopupMenu.borderInsets` 6,1,6,1, `PopupMenuSeparator.height` 9.
- The data lives in `crates/phpr-keymap/data/main-menu.json`; entries are action IDs, `"-"` (separator) or a
  nested menu.

## Differences from PhpStorm (open points)

- **Generated groups are missing.** PhpStorm fills these at runtime and they are not in the XML:
  recent projects, remote development, macros, custom tool window layouts, `TW.*` view modes, status bar
  widget toggles, toolbar action toggles, run/debug runner actions, "Learn" entries. Groups that are
  defined only through plugin `add-to-group` entries (for example most of **Git**, and the PHP-specific
  items under Code, Refactor, Run and Tools) are not captured yet. The **Git** menu is therefore empty.
- **View | Tool Windows** is generated at runtime in PhpStorm; it is built here from the
  `Activate*ToolWindow` actions of the keymap.
- Items that PHPR cannot perform yet are shown greyed out (PhpStorm would enable them); a submenu is
  greyed out when none of its entries is available. Implemented: Exit, Settings (logs a placeholder
  message), Create Desktop Entry, Project tool window (toggles the panel), Hide All Windows, Status Bar (check item).
- Metrics are placeholders: row height 28 px, minimum popup width 240 px, popup gutter 18 px
  (`Menu.maxGutterIconWidth`); measure them in PhpStorm.
- Mouse: submenus open immediately on hover (PhpStorm uses a short delay). Mouse wheel and touch are not handled.
- Menu text variants (`action.X.MainMenu.text`) are not used; the general text is shown.
- The Help items that lead to JetBrains services (Product on YouTube, Contact Support, the keymap PDF) are left out; see [jetbrains-references.md](../jetbrains-references.md).

## Behavior

| Input | Behavior |
|---|---|
| Click on a menu | Opens it; clicking it again (or elsewhere in the window) closes it |
| Hover another menu while one is open | Switches the open menu |
| `Alt` (pressed and released alone) | Activates the menu bar mode with underlined mnemonics; `Alt` again or `Esc` leaves it |
| `Alt`+mnemonic (`Alt+F`, `Alt+E`, ...) | Opens that menu with the first available item highlighted |
| `Down` / `Up` | Moves through the items, skipping separators and unavailable items, wrapping around |
| `Right` | Opens a submenu; otherwise moves to the next menu |
| `Left` | Closes a submenu; otherwise moves to the previous menu |
| `Enter` | Runs the highlighted action or opens the highlighted submenu |
| Mnemonic letter | Chooses the item or submenu with that mnemonic (repeated presses cycle) |
| `Esc` | Closes one submenu level, then the menu |

Screenshots: [File menu, Darcula](images/menu-file-darcula.png),
[View | Appearance, IntelliJ Light](images/menu-view-light.png).

## Menu tree

Generated from the sources above (`**bold**` = submenu, shortcut = first binding of the default keymap).

### File (`FileMenu`)

- `OpenFile` Open…
- `AttachProject` Attach Project…
- **Recent Projects** (`$LRU`)
  - `ManageRecentProjects` Manage Projects…
- `CloseProject` Close Project
- `CloseAllProjects` Close All Projects
- `CloseOtherProjects` Close Other Projects
- ---
- `ShowSettings` Settings… (`control alt S`)
- `ShowPlugins` Plugins…
- **File Properties** (`FilePropertiesGroup`)
  - `ChangeFileEncodingAction` File Encoding
  - `AssociateWithFileType` Associate with File Type…
  - `ToggleReadOnlyAttribute` Toggle Read-Only Attribute
- ---
- `SaveAll` Save All (`control S`)
- `Synchronize` Reload All from Disk (`control alt Y`)
- `InvalidateCaches` Invalidate Caches…
- ---
- **Manage IDE Settings** (`ExportImportGroup`)
  - `ImportSettings` Import Settings…
  - `ExportSettings` Export Settings…
  - ---
  - `RestoreDefaultSettings` Restore Default Settings…
- ---
- **Export** (`FileExportGroup`)
  - `ExportToHTML` Export Files or Selection to HTML…
- `Print` Print…
- `TogglePowerSave` Power Save Mode
- ---
- `Exit` Exit

### Edit (`EditMenu`)

- `$Undo` Undo (`control Z`)
- `$Redo` Redo (`control shift Z`)
- ---
- `$Cut` Cut (`control X`)
- `$Copy` Copy (`control C`)
- `CopyPaths` Copy Paths (`control shift C`)
- **Paste** (`PasteGroup`)
  - `$Paste` Paste (`control V`)
  - `PasteMultiple` Paste from History… (`control shift V`)
  - `EditorPasteSimple` Paste as Plain Text (`control alt shift V`)
- `$Delete` Delete (`DELETE`)
- ---
- `ToggleFindInSelection` Search in Selection Only (`control alt E`)
- **Find** (`FindMenuGroup`)
  - `Find` Find… (`control F`)
  - `Replace` Replace… (`control R`)
  - `FindNext` Find Next / Move to Next Occurrence (`F3`)
  - `FindPrevious` Find Previous / Move to Previous Occurrence (`shift F3`)
  - `SelectAllOccurrences` Select All Occurrences (`control alt shift J`)
  - `SelectNextOccurrence` Add Selection for Next Occurrence (`alt J`)
  - `UnselectPreviousOccurrence` Unselect Occurrence (`alt shift J`)
  - `ToggleFindInSelection` Search in Selection Only (`control alt E`)
  - `ToggleScrollToResultsDuringTypingAction` Scroll to Results During Typing
  - ---
  - `FindWordAtCaret` Next Occurrence of the Word at Caret (`control F3`)
  - `FindPrevWordAtCaret` Previous Occurrence of the Word at Caret (`control shift F3`)
  - ---
  - `FindInPath` Find in Files… (`control shift F`)
  - `ReplaceInPath` Replace in Files… (`control shift R`)
- ---
- `EditorToggleColumnMode` Column Selection Mode (`alt shift INSERT`)
- `$SelectAll` Select All (`control A`)
- `EditorAddCaretPerSelectedLine` Add Carets to Ends of Selected Lines (`shift alt G`)
- ---
- `EditorToggleCase` Toggle Case (`control shift U`)
- `EditorJoinLines` Join Lines (`control shift J`)
- `EditorDuplicate` Duplicate Line or Selection (`control D`)
- `FillParagraph` Fill Paragraph
- `EditorSortLines` Sort Lines
- `EditorReverseLines` Reverse Lines
- `EditorTranspose` Transpose
- ---
- `EditorUnindentSelection` Unindent Line or Selection (`shift TAB`)
- **Convert Indents** (`ConvertIndentsGroup`)
  - `ConvertIndentsToSpaces` To Spaces
  - `ConvertIndentsToTabs` To Tabs
- ---
- **Macros** (`Macros`)
  - `PlaybackLastMacro` Play Back Last Macro
  - `StartStopMacroRecording` Start/Stop Macro Recording
  - `EditMacros` Edit Macros
  - `PlaySavedMacrosAction` Play Saved Macros…
- ---
- `EmojiAndSymbols` Emoji \\&\\& Symbols

### View (`ViewMenu`)

- **Tool Windows** (`ToolWindowsGroup`)
  - `ActivateProjectToolWindow` Project (`alt 1`)
  - `ActivateCommitToolWindow` Commit (`alt 0`)
  - `ActivateStructureToolWindow` Structure (`alt 7`)
  - `ActivateBookmarksToolWindow` Bookmarks (`alt 2`)
  - `ActivateFavoritesToolWindow` Favorites
  - ---
  - `ActivateRunToolWindow` Run (`alt 4`)
  - `ActivateDebugToolWindow` Debug (`alt 5`)
  - `ActivateProblemsViewToolWindow` Problems (`alt 6`)
  - `ActivateFindToolWindow` Find (`alt 3`)
  - `ActivateServicesToolWindow` Services (`alt 8`)
  - `ActivateTerminalToolWindow` Terminal (`alt F12`)
  - `ActivateVersionControlToolWindow` Version Control (`alt 9`)
- **Appearance** (`ViewAppearanceGroup`)
  - `TogglePresentationMode` Toggle Presentation Mode
  - `ToggleDistractionFreeMode` Toggle Distraction Free Mode
  - `ToggleFullScreen` Toggle Full Screen Mode
  - `ToggleZenMode` Toggle Zen Mode
  - ---
  - `ToggleCompactMode` Compact Mode
  - `SwitchIdeScaleAction` Zoom IDE
  - ---
  - `ViewMainMenu` Main Menu
  - `ViewNewToolbarAction` Toolbar
  - `ViewObsoleteToolbarAction` Toolbar Classic
  - `ViewToolButtons` Tool Window Bars
  - `ViewStatusBar` Status Bar
- `EditSource` Jump to Source (`F4`)
- `OpenInRightSplit` Open in Right Split (`shift ENTER`)
- `ViewSource` Show Source (`control ENTER`)
- ---
- `RecentFilesFallback` Recent Files
- `SwitcherRecentEditedChangedToggleCheckBoxFallback` Toggle Changed Only Files
- `SwitcherIterateItemsFallback` Iterate Recent Files
- `RecentChangedFilesFallback` Recently Changed Files
- `RecentLocations` Recent Locations (`control shift E`)
- ---
- `CompareTwoFiles` Compare Files (`control D`)
- `CompareFileWithEditor` Compare File with Editor
- `CompareClipboardWithSelection` Compare with Clipboard
- ---
- `QuickChangeScheme` Quick Switch Scheme… (`control BACK_QUOTE`)
- **Active Editor** (`EditorToggleActions`)
  - `EditorToggleUseSoftWraps` Soft-Wrap
  - ---
  - `EditorToggleShowWhitespaces` Show Whitespaces
  - `EditorToggleShowLineNumbers` Show Line Numbers
  - `EditorToggleShowGutterIcons` Show Gutter Icons
  - `EditorToggleShowIndentLines` Show Indent Guides
  - ---
  - `EditorIncreaseFontSize` Increase Font Size
  - `EditorDecreaseFontSize` Decrease Font Size
- ---
- `EditorIncreaseFontSizeGlobal` Increase Font Size in All Editors (`alt shift PERIOD`)
- `EditorDecreaseFontSizeGlobal` Decrease Font Size in All Editors (`alt shift COMMA`)
- `EditorResetFontSizeGlobal` Reset Font Size in All Editors
- `ToggleFocusMode` Highlight Only Current Declaration
- ---
- **Bidi Text Base Direction** (`EditorBidiTextDirection`)
  - `EditorSetContentBasedBidiTextDirection` Content-Based
  - `EditorSetLtrBidiTextDirection` Left-to-Right
  - `EditorSetRtlBidiTextDirection` Right-to-Left

### Navigate (`GoToMenu`)

- `Back` Back (`control alt LEFT`)
- `Forward` Forward (`control alt RIGHT`)
- ---
- `SearchEverywhere` Search Everywhere (`double shift`)
- ---
- `GotoFile` Go to File… (`control shift N`)
- `GotoLine` Go to Line:Column… (`control G`)
- ---
- `GotoNextError` Next Highlighted Error (`F2`)
- `GotoPreviousError` Previous Highlighted Error (`shift F2`)
- `JumpToLastChange` Last Edit Location (`control shift BACK_SPACE`)
- `JumpToNextChange` Next Edit Location
- ---
- **Navigate in File** (`NavigateInFileGroup`)
  - `MethodDown` Next Method (`alt DOWN`)
  - `MethodUp` Previous Method (`alt UP`)
  - ---
  - `NextTemplateParameter` Next Live Template Parameter
  - `PrevTemplateParameter` Previous Live Template Parameter
  - `GotoCustomRegion` Custom Folding… (`control alt PERIOD`)
- `PreviousOccurence` Previous Occurrence (`control alt UP`)
- `NextOccurence` Next Occurrence (`control alt DOWN`)

### Code (`CodeMenu`)

- `OverrideMethods` Override Methods… (`control O`)
- `ImplementMethods` Implement Methods… (`control I`)
- `Generate` Generate… (`alt INSERT`)
- ---
- `InspectCode` Inspect Code…
- `CodeCleanup` Code Cleanup…
- **Analyze Code** (`AnalyzeActionsPopup`)
  - `SilentCodeCleanup` Silent Code Cleanup
  - `PopupHector` Configure Current File Analysis… (`ctrl alt shift H`)
  - `ViewOfflineInspection` View Offline Inspection Results…
  - ---
  - `SliceBackward` Analyze Data Flow to Here…
  - `SliceForward` Analyze Data Flow from Here…
- `Unscramble` Analyze Stack Trace or Thread Dump…
- ---
- `InsertLiveTemplate` Insert Live Template… (`control J`)
- `SaveAsTemplate` Save as Live Template…
- ---
- `SurroundWith` Surround With… (`control alt T`)
- `Unwrap` Unwrap/Remove… (`control shift DELETE`)
- ---
- **Folding** (`FoldingGroup`)
  - `ExpandRegion` Expand (`control ADD`)
  - `ExpandRegionRecursively` Expand Recursively (`control alt ADD`)
  - `ExpandAllRegions` Expand All (`control shift ADD`)
  - ---
  - `CollapseRegion` Collapse (`control SUBTRACT`)
  - `CollapseRegionRecursively` Collapse Recursively (`control alt SUBTRACT`)
  - `CollapseAllRegions` Collapse All (`control shift SUBTRACT`)
  - ---
  - **Expand to Level** (`ExpandToLevel`)
    - `ExpandToLevel1` 1 (`control MULTIPLY, 1`)
    - `ExpandToLevel2` 2 (`control MULTIPLY, 2`)
    - `ExpandToLevel3` 3 (`control MULTIPLY, 3`)
    - `ExpandToLevel4` 4 (`control MULTIPLY, 4`)
    - `ExpandToLevel5` 5 (`control MULTIPLY, 5`)
  - **Expand All to Level** (`ExpandAllToLevel`)
    - `ExpandAllToLevel1` 1 (`control shift MULTIPLY, 1`)
    - `ExpandAllToLevel2` 2 (`control shift MULTIPLY, 2`)
    - `ExpandAllToLevel3` 3 (`control shift MULTIPLY, 3`)
    - `ExpandAllToLevel4` 4 (`control shift MULTIPLY, 4`)
    - `ExpandAllToLevel5` 5 (`control shift MULTIPLY, 5`)
  - ---
  - `ExpandDocComments` Expand Doc Comments
  - `CollapseDocComments` Collapse Doc Comments
  - ---
  - `ExpandCollapseToggleAction` Toggle Folding
  - ---
  - `CollapseSelection` Fold Selection / Remove Region (`control PERIOD`)
  - `CollapseBlock` Fold Code Block (`control shift PERIOD`)
- ---
- `CommentByLineComment` Comment with Line Comment (`control SLASH`)
- `CommentByBlockComment` Comment with Block Comment (`control shift SLASH`)
- `ReformatCode` Reformat Code (`control alt L`)
- `ShowReformatFileDialog` Reformat File… (`control shift alt L`)
- `AutoIndentLines` Auto-Indent Lines (`control alt I`)
- `OptimizeImports` Optimize Imports (`control alt O`)
- `RearrangeCode` Rearrange Code
- ---
- `MoveStatementDown` Move Statement Down (`control shift DOWN`)
- `MoveStatementUp` Move Statement Up (`control shift UP`)
- `MoveElementLeft` Move Element Left (`control alt shift LEFT`)
- `MoveElementRight` Move Element Right (`control alt shift RIGHT`)
- `MoveLineDown` Move Line Down (`alt shift DOWN`)
- `MoveLineUp` Move Line Up (`alt shift UP`)

### Refactor (`RefactoringMenu`)

- `Refactorings.QuickListPopupAction` Refactor This… (`control alt shift T`)
- `RenameElement` Rename… (`shift F6`)
- `ChangeSignature` Change Signature… (`control F6`)
- ---
- **Extract/Introduce** (`IntroduceActionsGroup`)
  - `IntroduceVariable` Introduce Variable… (`control alt V`)
  - `IntroduceConstant` Introduce Constant… (`control alt C`)
  - `IntroduceField` Introduce Field… (`control alt F`)
  - `IntroduceParameter` Introduce Parameter… (`control alt P`)
  - ---
  - `IntroduceParameterObject` Introduce Parameter Object…
  - ---
  - `ExtractMethod` Extract Method… (`control alt M`)
  - ---
  - `ExtractClass` Extract Delegate…
  - `ExtractInclude` Include File…
  - `ExtractInterface` Extract Interface…
  - `ExtractSuperclass` Extract Superclass…
  - `ExtractModule` Extract Module…
- `Inline` Inline… (`control alt N`)
- ---
- `Move` Move… (`F6`)
- `CopyElement` Copy… (`F5`)
- `SafeDelete` Safe Delete… (`alt DELETE`)
- ---
- `MembersPullUp` Pull Members Up…
- `MemberPushDown` Push Members Down…
- `InvertBoolean` Invert Boolean…

### Run (`RunMenu`)

- `ChooseRunConfiguration` Run… (`alt shift F10`)
- `ChooseDebugConfiguration` Debug… (`alt shift F9`)
- `editRunConfigurations` Edit Configurations…
- ---
- `Stop` Stop (`control F2`)
- `StopBackgroundProcesses` Stop Background Processes… (`control shift F2`)
- `ShowLiveRunConfigurations` Show Running List

### Tools (`ToolsMenu`)

- `CreateDesktopEntry` Create Desktop Entry… (Linux and other Unix except macOS; see
  [desktop-entry.md](desktop-entry.md))

### Git (`VcsGroups`)


### Window (`WindowMenu`)

- `MinimizeCurrentWindow` Minimize
- `ZoomCurrentWindow` Zoom
- `MoveWindowBuiltinDisplayAction` Move to Built-in Display
- **Tool Window Layouts** (`LayoutsGroup`)
  - `RestoreFactoryDefaultLayout` Default
  - ---
  - `RestoreDefaultLayout` Restore Current Layout (`shift F12`)
  - `StoreDefaultLayout` Save Changes in Current Layout
  - `StoreNewLayout` Save Current Layout as New…
- ---
- **Active Tool Window** (`ActiveToolwindowGroup`)
  - `HideActiveWindow` Hide Active Tool Window (`shift ESCAPE`)
  - `HideSideWindows` Hide Side Tool Windows
  - `HideBottomWindows` Hide Bottom Tool Windows
  - `HideAllWindows` Hide All Tool Windows (`control shift F12`)
  - `PinToolwindowTab` Pin Active Tool Window Tab
  - `JumpToLastWindow` Jump to Last Tool Window (`F12`)
  - `DockToolWindow` Dock
  - ---
  - `NextTab` Select Next Tab (`alt RIGHT`)
  - `PreviousTab` Select Previous Tab (`alt LEFT`)
  - `CloseActiveTab` Close Active Tab (`control shift F4`)
  - `TW.CloseOtherTabs` Close Other Tabs
  - `TW.CloseAllTabs` Close All Tabs
  - ---
  - `TW.SplitRight` Split Right
  - `TW.SplitAndMoveRight` Split and Move Right
  - `TW.SplitDown` Split Down
  - `TW.SplitAndMoveDown` Split and Move Down
  - `TW.Unsplit` Unsplit
  - `TW.MoveToNextSplitter` Go to Next Splitter
  - `TW.MoveToPreviousSplitter` Go to Previous Splitter
  - ---
  - `ToggleContentUiTypeMode` Group Tabs
  - `ShowContent` Show List of Tabs (`alt DOWN`)
  - **Resize** (`ResizeToolWindowGroup`)
    - `ResizeToolWindowLeft` Stretch to Left (`control alt shift LEFT`)
    - `ResizeToolWindowRight` Stretch to Right (`control alt shift RIGHT`)
    - `ResizeToolWindowUp` Stretch to Top (`control alt shift UP`)
    - `ResizeToolWindowDown` Stretch to Bottom (`control alt shift DOWN`)
- **Editor Tabs** (`EditorTabsGroup`)
  - `NextTab` Select Next Tab (`alt RIGHT`)
  - `PreviousTab` Select Previous Tab (`alt LEFT`)
  - `PinActiveEditorTab` Pin Active Tab
  - `KeepTabOpen` Keep Tab Open
  - `TabList` Show Hidden Tabs
  - ---
  - `CloseContent` Close Tab (`control F4`)
  - `CloseAllEditorsButActive` Close Other Tabs
  - `CloseAllEditors` Close All Tabs
  - `CloseAllUnpinnedEditors` Close All but Pinned
  - `CloseAllToTheLeft` Close Tabs to the Left
  - `CloseAllToTheRight` Close Tabs to the Right
  - `CloseAllReadonly` Close All Read-Only Tabs
  - ---
  - `ReopenClosedTab` Reopen Closed Tab
  - `SplitVertically` Split Right
  - `MoveTabRight` Split and Move Right
  - `SplitHorizontally` Split Down
  - `MoveTabDown` Split and Move Down
  - `StretchSplitToTop` Stretch Editor to Top
  - `StretchSplitToLeft` Stretch Editor to Left
  - `StretchSplitToBottom` Stretch Editor to Bottom
  - `StretchSplitToRight` Stretch Editor to Right
  - `ChangeSplitOrientation` Change Splitter Orientation
  - `Unsplit` Unsplit
  - `UnsplitAll` Unsplit All
  - `NextSplitter` Go to Next Splitter
  - `PrevSplitter` Go to Previous Splitter
  - ---
  - `ConfigureEditorTabs` Configure Editor Tabs…
- **Notifications** (`Notifications`)
  - `CloseFirstNotification` Close First
  - `CloseAllNotifications` Close All
- **Processes** (`BackgroundTasks`)
  - `ShowProcessWindow` Show
  - `AutoShowProcessWindow` Auto Show
- ---
- `NextProjectWindow` Next Project Window (`control alt CLOSE_BRACKET`)
- `PreviousProjectWindow` Previous Project Window (`control alt OPEN_BRACKET`)
- `MergeAllWindowsAction` Merge All Project Windows

### Help (`HelpMenu`)

- `GotoAction` Find Action… (`control shift A`)
- ---
- `HelpTopics` Help
- ---
- `OnlineDocAction` Getting Started
- `Help.JetBrainsTV` Product on YouTube
- `Help.KeymapReference` Keyboard Shortcuts PDF
- ---
- `TechnicalSupport` Contact Support…
- `ReportProblem` Submit a Bug Report…
- `SendFeedback` Submit Feedback…
- ---
- `ShowLog` Show Log in File Manager
- `CollectZippedLogs` Collect Logs and Diagnostic Data
- ---
- **Diagnostic Tools** (`HelpDiagnosticTools`)
  - `Performance.ActivityMonitor` Activity Monitor…
  - `Performance.DumpThreads` Dump Threads
  - ---
  - `LogDebugConfigure` Debug Log Settings…
  - `BrowseSpecialPaths` Special Files and Folders…
  - `CollectTroubleshootingInformation` Collect Troubleshooting Information
  - `ResetWindowsDefenderNotification` Restart Microsoft Defender Notification
- `performancePlugin.ShowMemoryDialogAction` Change Memory Settings
- `EditCustomProperties` Edit Custom Properties…
- `EditCustomVmOptions` Edit Custom VM Options…
- `DeleteOldAppDirs` Delete Leftover IDE Directories…
- ---
- `CheckForUpdate` Check for Updates…
- `About` About

## Submenus and the mouse

A submenu stays open over its greyed out entries. While it is open, another row of the parent menu
only takes over after the mouse rested there for 300 ms, so that a diagonal way into the submenu
does not close it. The delay is PHPR's choice and was not compared with PhpStorm.
