# Keymap and action IDs

Reference for the action system (`phpr-keymap`, ticket #22).

## Source

- **Keymap:** PhpStorm 2026.3, `lib/intellij.platform.resources.jar` -> `keymaps/$default.xml`
  (the "Default" keymap for Windows and Linux; 420 actions with shortcuts).
- **Texts and descriptions:** `lib/intellij.platform.resources.en.jar` ->
  `messages/ActionsBundle.properties` (`action.<ID>.text` / `.description`; `_` marks the mnemonic).
- Only the action IDs, texts and shortcuts (facts about the default configuration) are taken over,
  as data in `crates/phpr-keymap/data/`. No JetBrains code or files are copied.
- Tool window activation actions (`Activate*ToolWindow`) are generated at runtime in PhpStorm and have
  no bundle entry; their texts here are derived (`Activate <Name> Tool Window`).

## Model

| Concept | PHPR | PhpStorm |
|---|---|---|
| Action | `Action` (`ActionId`, text, mnemonic, description, required context flags, optional predicate, handler) | `AnAction` / `<action id>` |
| Dispatch | `ActionRegistry::dispatch(id, ctx)`: unknown -> error, disabled -> `Disabled`, no handler -> `NoHandler` | `ActionManager` |
| Shortcut | `Chord`, `Sequence` (two strokes), `DoubleModifier` | `keyboard-shortcut`, `keyboard-gesture-shortcut` (`dblClick`) |
| Keystroke syntax | `ctrl alt S`, `shift TAB`, `ctrl K, ctrl C`, `double shift` (same key names as the keymap XML) | `control alt S` |
| Resolution | an enabled single chord wins over a sequence with the same first stroke; the first enabled binding in file order wins on equal shortcuts | |
| Mouse shortcuts | not modelled yet (`alt button1`, ...) | `mouse-shortcut` |

Context flags (the "enabled predicate" input): `project_open`, `editor_focused`,
`tool_window_focused`, `project_view_focused`, `modal_dialog`. Which actions require the editor is an
approximation (editor-specific IDs such as `Editor*`, `Comment*`, `Move*`, `Find*`); refine it when
the features arrive.

## Open points

- The double-modifier time window (`DoubleModifierDetector::DEFAULT_THRESHOLD`, 500 ms) is a placeholder; measure
  PhpStorm's behavior.
- Numpad keys: GPUI reports keypad keys like the main keys, so `NUMPAD*` bindings do not match yet.
- Platform variants: the data model has a `platform` field (`windows-linux`, `macos`); only the
  `windows-linux` keymap exists. macOS needs `Mac OS X 10.5+.xml`.
- Verify each ID, text and shortcut
  against Settings | Keymap of the running IDE when a feature is implemented.

## First batch

Generated from the two sources above (105 actions).

| Action ID | Text | Shortcuts | Group |
|---|---|---|---|
| `SaveAll` | Save All | `control S` | File |
| `Synchronize` | Reload All from Disk | `control alt Y` | File |
| `NewElement` | New… | `alt INSERT` | File |
| `ShowSettings` | Settings… | `control alt S` | File |
| `ShowProjectStructureSettings` | Project Structure… | `control alt shift S` | File |
| `CloseContent` | Close Tab | `control F4` | File |
| `CloseActiveTab` | Close Active Tab | `control shift F4` | File |
| `$Undo` | Undo | `control Z`, `alt BACK_SPACE` | Edit |
| `$Redo` | Redo | `control shift Z`, `alt shift BACK_SPACE` | Edit |
| `$Cut` | Cut | `control X`, `shift DELETE` | Edit |
| `$Copy` | Copy | `control C`, `control INSERT` | Edit |
| `$Paste` | Paste | `control V`, `shift INSERT` | Edit |
| `$Delete` | Delete | `DELETE` | Edit |
| `$SelectAll` | Select All | `control A` | Edit |
| `PasteMultiple` | Paste from History… | `control shift V`, `control shift INSERT` | Edit |
| `EditorPasteSimple` | Paste as Plain Text | `control alt shift V` | Edit |
| `EditorDuplicate` | Duplicate Line or Selection | `control D` | Edit |
| `EditorDeleteLine` | Delete Line | `control Y` | Edit |
| `EditorDeleteToWordStart` | Delete to Word Start | `control BACK_SPACE` | Edit |
| `EditorDeleteToWordEnd` | Delete to Word End | `control DELETE` | Edit |
| `EditorJoinLines` | Join Lines | `control shift J` | Edit |
| `EditorToggleCase` | Toggle Case | `control shift U` | Edit |
| `EditorSelectWord` | Extend Selection | `control W` | Edit |
| `EditorUnSelectWord` | Shrink Selection | `control shift W` | Edit |
| `EditorStartNewLine` | Start New Line | `shift ENTER` | Edit |
| `EditorStartNewLineBefore` | Start New Line Before Current | `control alt ENTER` | Edit |
| `EditorCompleteStatement` | Complete Current Statement | `control shift ENTER` | Edit |
| `CommentByLineComment` | Comment with Line Comment | `control SLASH`, `control DIVIDE` | Edit |
| `CommentByBlockComment` | Comment with Block Comment | `control shift SLASH`, `control shift DIVIDE` | Edit |
| `ReformatCode` | Reformat Code | `control alt L` | Edit |
| `OptimizeImports` | Optimize Imports | `control alt O` | Edit |
| `AutoIndentLines` | Auto-Indent Lines | `control alt I` | Edit |
| `EditorIndentSelection` | Indent Selection | `TAB` | Edit |
| `EditorUnindentSelection` | Unindent Line or Selection | `shift TAB` | Edit |
| `MoveLineUp` | Move Line Up | `alt shift UP` | Edit |
| `MoveLineDown` | Move Line Down | `alt shift DOWN` | Edit |
| `MoveStatementUp` | Move Statement Up | `control shift UP` | Edit |
| `MoveStatementDown` | Move Statement Down | `control shift DOWN` | Edit |
| `EditorAddCaretPerSelectedLine` | Add Carets to Ends of Selected Lines | `shift alt G` | Edit |
| `SelectNextOccurrence` | Add Selection for Next Occurrence | `alt J` | Edit |
| `UnselectPreviousOccurrence` | Unselect Occurrence | `alt shift J` | Edit |
| `SelectAllOccurrences` | Select All Occurrences | `control alt shift J` | Edit |
| `EditorToggleColumnMode` | Column Selection Mode | `alt shift INSERT` | Edit |
| `Find` | Find… | `control F`, `alt F3` | Edit |
| `FindNext` | Find Next / Move to Next Occurrence | `F3`, `control L` | Edit |
| `FindPrevious` | Find Previous / Move to Previous Occurrence | `shift F3`, `control shift L` | Edit |
| `Replace` | Replace… | `control R` | Edit |
| `FindInPath` | Find in Files… | `control shift F` | Edit |
| `ReplaceInPath` | Replace in Files… | `control shift R` | Edit |
| `FindWordAtCaret` | Next Occurrence of the Word at Caret | `control F3` | Edit |
| `ExpandRegion` | Expand | `control ADD`, `control EQUALS` | Edit |
| `CollapseRegion` | Collapse | `control SUBTRACT`, `control MINUS` | Edit |
| `ExpandAllRegions` | Expand All | `control shift ADD`, `control shift EQUALS` | Edit |
| `CollapseAllRegions` | Collapse All | `control shift SUBTRACT`, `control shift MINUS` | Edit |
| `ExpandRegionRecursively` | Expand Recursively | `control alt ADD`, `control alt EQUALS` | Edit |
| `CollapseRegionRecursively` | Collapse Recursively | `control alt SUBTRACT`, `control alt MINUS` | Edit |
| `ExpandAllToLevel1` | 1 | `control shift MULTIPLY, 1`, `control shift MULTIPLY, NUMPAD1` | Edit |
| `GotoFile` | Go to File… | `control shift N` | Navigate |
| `GotoClass` | Go to Class… | `control N` | Navigate |
| `GotoSymbol` | Go to Symbol… | `control shift alt N` | Navigate |
| `GotoAction` | Find Action… | `control shift A` | Navigate |
| `SearchEverywhere` | Search Everywhere | `double shift` | Navigate |
| `GotoLine` | Go to Line:Column… | `control G` | Navigate |
| `GotoDeclaration` | Go to Declaration or Usages | `control B` | Navigate |
| `GotoTypeDeclaration` | Go to Type Declaration | `control shift B` | Navigate |
| `GotoImplementation` | Go to Implementation(s) | `control alt B` | Navigate |
| `GotoSuperMethod` | Go to Super Method | `control U` | Navigate |
| `FileStructurePopup` | File Structure | `control F12` | Navigate |
| `ShowUsages` | Show Usages | `control alt F7` | Navigate |
| `FindUsages` | Find Usages | `alt F7` | Navigate |
| `Back` | Back | `control alt LEFT` | Navigate |
| `Forward` | Forward | `control alt RIGHT` | Navigate |
| `RecentFiles` | Recent Files | `control E` | Navigate |
| `RecentLocations` | Recent Locations | `control shift E` | Navigate |
| `JumpToLastChange` | Last Edit Location | `control shift BACK_SPACE` | Navigate |
| `NextTab` | Select Next Tab | `alt RIGHT` | Navigate |
| `PreviousTab` | Select Previous Tab | `alt LEFT` | Navigate |
| `ToggleBookmark` | Toggle Bookmark | `F11` | Navigate |
| `ShowBookmarks` | Show Bookmarks… | `shift F11` | Navigate |
| `GotoNextError` | Next Highlighted Error | `F2` | Navigate |
| `GotoPreviousError` | Previous Highlighted Error | `shift F2` | Navigate |
| `MethodDown` | Next Method | `alt DOWN` | Navigate |
| `MethodUp` | Previous Method | `alt UP` | Navigate |
| `EditorMatchBrace` | Move Caret to Matching Brace | `control shift M` | Navigate |
| `SelectIn` | Select In… | `alt F1` | Navigate |
| `NextEditorTab` | Select Next Tab in Multi-Editor File | `alt shift RIGHT` | Navigate |
| `PreviousEditorTab` | Select Previous Tab in Multi-Editor File | `alt shift LEFT` | Navigate |
| `ShowNavBar` | Navigation Bar | `alt HOME` | Navigate |
| `ActivateProjectToolWindow` | Activate Project Tool Window | `alt 1` | Navigate |
| `HideAllWindows` | Hide All Tool Windows | `control shift F12` | Navigate |
| `JumpToLastWindow` | Jump to Last Tool Window | `F12` | Navigate |
| `GotoRelated` | Related Symbol… | `control alt HOME` | Navigate |
| `ActivateStructureToolWindow` | Activate Structure Tool Window | `alt 7` | Window |
| `ActivateFindToolWindow` | Activate Find Tool Window | `alt 3` | Window |
| `ActivateTerminalToolWindow` | Activate Terminal Tool Window | `alt F12` | Window |
| `ActivateVersionControlToolWindow` | Activate Version Control Tool Window | `alt 9` | Window |
| `ActivateCommitToolWindow` | Activate Commit Tool Window | `alt 0` | Window |
| `ActivateServicesToolWindow` | Activate Services Tool Window | `alt 8` | Window |
| `ActivateProblemsViewToolWindow` | Activate Problems Tool Window | `alt 6` | Window |
| `ActivateDebugToolWindow` | Activate Debug Tool Window | `alt 5` | Window |
| `ActivateRunToolWindow` | Activate Run Tool Window | `alt 4` | Window |
| `ActivateFavoritesToolWindow` | Activate Favorites Tool Window | – | Window |
| `ActivateBookmarksToolWindow` | Activate Bookmarks Tool Window | `alt 2` | Window |
| `HideActiveWindow` | Hide Active Tool Window | `shift ESCAPE` | Window |
| `ResizeToolWindowLeft` | Stretch to Left | `control alt shift LEFT` | Window |
