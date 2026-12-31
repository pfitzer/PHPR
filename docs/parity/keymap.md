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
  no bundle entry; their texts are the tool window names (`Project`, `Commit`, ...).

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
- GNOME takes some of the shortcuts before PHPR sees them: `gnome-shortcuts.md` lists them and how to
  free them.
- Verify each ID, text and shortcut
  against Settings | Keymap of the running IDE when a feature is implemented.

## Catalog

Generated from the two sources above: the first batch (file, edit, navigation, window) plus every
action that appears in the main menu (345 actions). Actions without a shortcut show "–".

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
| `HighlightUsagesInFile` | Highlight Usages in File | `control shift F7` | Navigate |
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
| `ActivateProjectToolWindow` | Project | `alt 1` | Navigate |
| `HideAllWindows` | Hide All Tool Windows | `control shift F12` | Navigate |
| `JumpToLastWindow` | Jump to Last Tool Window | `F12` | Navigate |
| `GotoRelated` | Related Symbol… | `control alt HOME` | Navigate |
| `ActivateStructureToolWindow` | Structure | `alt 7` | Window |
| `ActivateFindToolWindow` | Find | `alt 3` | Window |
| `ActivateTerminalToolWindow` | Terminal | `alt F12` | Window |
| `ActivateVersionControlToolWindow` | Version Control | `alt 9` | Window |
| `ActivateCommitToolWindow` | Commit | `alt 0` | Window |
| `ActivateServicesToolWindow` | Services | `alt 8` | Window |
| `ActivateProblemsViewToolWindow` | Problems | `alt 6` | Window |
| `ActivateDebugToolWindow` | Debug | `alt 5` | Window |
| `ActivateRunToolWindow` | Run | `alt 4` | Window |
| `ActivateFavoritesToolWindow` | Favorites | – | Window |
| `ActivateBookmarksToolWindow` | Bookmarks | `alt 2` | Window |
| `HideActiveWindow` | Hide Active Tool Window | `shift ESCAPE` | Window |
| `ResizeToolWindowLeft` | Stretch to Left | `control alt shift LEFT` | Window |
| `EditorLeft` | Left | `LEFT` | Editor |
| `EditorRight` | Right | `RIGHT` | Editor |
| `EditorUp` | Up | `UP` | Editor |
| `EditorDown` | Down | `DOWN` | Editor |
| `EditorLeftWithSelection` | Left with Selection | `shift LEFT` | Editor |
| `EditorRightWithSelection` | Right with Selection | `shift RIGHT` | Editor |
| `EditorUpWithSelection` | Up with Selection | `shift UP` | Editor |
| `EditorDownWithSelection` | Down with Selection | `shift DOWN` | Editor |
| `EditorLineStart` | Move Caret to Line Start | `HOME` | Editor |
| `EditorLineEnd` | Move Caret to Line End | `END` | Editor |
| `EditorLineStartWithSelection` | Move Caret to Line Start with Selection | `shift HOME` | Editor |
| `EditorLineEndWithSelection` | Move Caret to Line End with Selection | `shift END` | Editor |
| `EditorTextStart` | Move Caret to Text Start | `control HOME` | Editor |
| `EditorTextEnd` | Move Caret to Text End | `control END` | Editor |
| `EditorTextStartWithSelection` | Move Caret to Text Start with Selection | `control shift HOME` | Editor |
| `EditorTextEndWithSelection` | Move Caret to Text End with Selection | `control shift END` | Editor |
| `EditorPreviousWord` | Move Caret to Previous Word | `control LEFT` | Editor |
| `EditorNextWord` | Move Caret to Next Word | `control RIGHT` | Editor |
| `EditorPreviousWordWithSelection` | Move Caret to Previous Word with Selection | `control shift LEFT` | Editor |
| `EditorNextWordWithSelection` | Move Caret to Next Word with Selection | `control shift RIGHT` | Editor |
| `EditorPageUp` | Page Up | `PAGE_UP` | Editor |
| `EditorPageDown` | Page Down | `PAGE_DOWN` | Editor |
| `EditorPageUpWithSelection` | Page Up with Selection | `shift PAGE_UP` | Editor |
| `EditorPageDownWithSelection` | Page Down with Selection | `shift PAGE_DOWN` | Editor |
| `EditorBackSpace` | Backspace | `BACK_SPACE`, `shift BACK_SPACE` | Editor |
| `EditorEnter` | Enter | `ENTER` | Editor |
| `EditorTab` | Tab | `TAB` | Editor |
| `EditorScrollUp` | Scroll Up | `control UP` | Editor |
| `EditorScrollDown` | Scroll Down | `control DOWN` | Editor |
| `OpenFile` | Open… | – | File |
| `AttachProject` | Attach Project… | – | File |
| `ManageRecentProjects` | Manage Projects… | – | File |
| `CloseProject` | Close Project | – | File |
| `CloseAllProjects` | Close All Projects | – | File |
| `CloseOtherProjects` | Close Other Projects | – | File |
| `ShowPlugins` | Plugins… | – | File |
| `ChangeFileEncodingAction` | File Encoding | – | File |
| `AssociateWithFileType` | Associate with File Type… | – | File |
| `ToggleReadOnlyAttribute` | Toggle Read-Only Attribute | – | File |
| `InvalidateCaches` | Invalidate Caches… | – | File |
| `ImportSettings` | Import Settings… | – | File |
| `ExportSettings` | Export Settings… | – | File |
| `RestoreDefaultSettings` | Restore Default Settings… | – | File |
| `ExportToHTML` | Export Files or Selection to HTML… | – | File |
| `Print` | Print… | – | File |
| `TogglePowerSave` | Power Save Mode | – | File |
| `Exit` | Exit | – | File |
| `CopyPaths` | Copy Paths | `control shift C` | Edit |
| `ToggleFindInSelection` | Search in Selection Only | `control alt E` | Edit |
| `ToggleScrollToResultsDuringTypingAction` | Scroll to Results During Typing | – | Edit |
| `FindPrevWordAtCaret` | Previous Occurrence of the Word at Caret | `control shift F3` | Edit |
| `FillParagraph` | Fill Paragraph | – | Edit |
| `EditorSortLines` | Sort Lines | – | Edit |
| `EditorReverseLines` | Reverse Lines | – | Edit |
| `EditorTranspose` | Transpose | – | Edit |
| `ConvertIndentsToSpaces` | To Spaces | – | Edit |
| `ConvertIndentsToTabs` | To Tabs | – | Edit |
| `PlaybackLastMacro` | Play Back Last Macro | – | Edit |
| `StartStopMacroRecording` | Start/Stop Macro Recording | – | Edit |
| `EditMacros` | Edit Macros | – | Edit |
| `PlaySavedMacrosAction` | Play Saved Macros… | – | Edit |
| `EmojiAndSymbols` | Emoji \\&\\& Symbols | – | Edit |
| `TogglePresentationMode` | Toggle Presentation Mode | – | View |
| `ToggleDistractionFreeMode` | Toggle Distraction Free Mode | – | View |
| `ToggleFullScreen` | Toggle Full Screen Mode | – | View |
| `ToggleZenMode` | Toggle Zen Mode | – | View |
| `ToggleCompactMode` | Compact Mode | – | View |
| `SwitchIdeScaleAction` | Zoom IDE | – | View |
| `ViewMainMenu` | Main Menu | – | View |
| `ViewNewToolbarAction` | Toolbar | – | View |
| `ViewObsoleteToolbarAction` | Toolbar Classic | – | View |
| `ViewToolButtons` | Tool Window Bars | – | View |
| `ViewStatusBar` | Status Bar | – | View |
| `EditSource` | Jump to Source | `F4` | View |
| `OpenInRightSplit` | Open in Right Split | `shift ENTER` | View |
| `ViewSource` | Show Source | `control ENTER` | View |
| `RecentFilesFallback` | Recent Files | – | View |
| `SwitcherRecentEditedChangedToggleCheckBoxFallback` | Toggle Changed Only Files | – | View |
| `SwitcherIterateItemsFallback` | Iterate Recent Files | – | View |
| `RecentChangedFilesFallback` | Recently Changed Files | – | View |
| `CompareTwoFiles` | Compare Files | `control D` | View |
| `CompareFileWithEditor` | Compare File with Editor | – | View |
| `CompareClipboardWithSelection` | Compare with Clipboard | – | View |
| `QuickChangeScheme` | Quick Switch Scheme… | `control BACK_QUOTE` | View |
| `EditorToggleUseSoftWraps` | Soft-Wrap | – | View |
| `EditorToggleShowWhitespaces` | Show Whitespaces | – | View |
| `EditorToggleShowLineNumbers` | Show Line Numbers | – | View |
| `EditorToggleShowGutterIcons` | Show Gutter Icons | – | View |
| `EditorToggleShowIndentLines` | Show Indent Guides | – | View |
| `EditorIncreaseFontSize` | Increase Font Size | – | View |
| `EditorDecreaseFontSize` | Decrease Font Size | – | View |
| `EditorIncreaseFontSizeGlobal` | Increase Font Size in All Editors | `alt shift PERIOD` | View |
| `EditorDecreaseFontSizeGlobal` | Decrease Font Size in All Editors | `alt shift COMMA` | View |
| `EditorResetFontSizeGlobal` | Reset Font Size in All Editors | – | View |
| `ToggleFocusMode` | Highlight Only Current Declaration | – | View |
| `EditorSetContentBasedBidiTextDirection` | Content-Based | – | View |
| `EditorSetLtrBidiTextDirection` | Left-to-Right | – | View |
| `EditorSetRtlBidiTextDirection` | Right-to-Left | – | View |
| `JumpToNextChange` | Next Edit Location | – | Navigate |
| `NextTemplateParameter` | Next Live Template Parameter | – | Navigate |
| `PrevTemplateParameter` | Previous Live Template Parameter | – | Navigate |
| `GotoCustomRegion` | Custom Folding… | `control alt PERIOD` | Navigate |
| `PreviousOccurence` | Previous Occurrence | `control alt UP` | Navigate |
| `NextOccurence` | Next Occurrence | `control alt DOWN` | Navigate |
| `OverrideMethods` | Override Methods… | `control O` | Code |
| `ImplementMethods` | Implement Methods… | `control I` | Code |
| `Generate` | Generate… | `alt INSERT` | Code |
| `InspectCode` | Inspect Code… | – | Code |
| `CodeCleanup` | Code Cleanup… | – | Code |
| `SilentCodeCleanup` | Silent Code Cleanup | – | Code |
| `PopupHector` | Configure Current File Analysis… | `ctrl alt shift H` | Code |
| `ViewOfflineInspection` | View Offline Inspection Results… | – | Code |
| `SliceBackward` | Analyze Data Flow to Here… | – | Code |
| `SliceForward` | Analyze Data Flow from Here… | – | Code |
| `Unscramble` | Analyze Stack Trace or Thread Dump… | – | Code |
| `InsertLiveTemplate` | Insert Live Template… | `control J` | Code |
| `SaveAsTemplate` | Save as Live Template… | – | Code |
| `SurroundWith` | Surround With… | `control alt T` | Code |
| `Unwrap` | Unwrap/Remove… | `control shift DELETE` | Code |
| `ExpandToLevel1` | 1 | `control MULTIPLY, 1`, `control MULTIPLY, NUMPAD1` | Code |
| `ExpandToLevel2` | 2 | `control MULTIPLY, 2`, `control MULTIPLY, NUMPAD2` | Code |
| `ExpandToLevel3` | 3 | `control MULTIPLY, 3`, `control MULTIPLY, NUMPAD3` | Code |
| `ExpandToLevel4` | 4 | `control MULTIPLY, 4`, `control MULTIPLY, NUMPAD4` | Code |
| `ExpandToLevel5` | 5 | `control MULTIPLY, 5`, `control MULTIPLY, NUMPAD5` | Code |
| `ExpandAllToLevel2` | 2 | `control shift MULTIPLY, 2`, `control shift MULTIPLY, NUMPAD2` | Code |
| `ExpandAllToLevel3` | 3 | `control shift MULTIPLY, 3`, `control shift MULTIPLY, NUMPAD3` | Code |
| `ExpandAllToLevel4` | 4 | `control shift MULTIPLY, 4`, `control shift MULTIPLY, NUMPAD4` | Code |
| `ExpandAllToLevel5` | 5 | `control shift MULTIPLY, 5`, `control shift MULTIPLY, NUMPAD5` | Code |
| `ExpandDocComments` | Expand Doc Comments | – | Code |
| `CollapseDocComments` | Collapse Doc Comments | – | Code |
| `ExpandCollapseToggleAction` | Toggle Folding | – | Code |
| `CollapseSelection` | Fold Selection / Remove Region | `control PERIOD` | Code |
| `CollapseBlock` | Fold Code Block | `control shift PERIOD` | Code |
| `ShowReformatFileDialog` | Reformat File… | `control shift alt L` | Code |
| `RearrangeCode` | Rearrange Code | – | Code |
| `MoveElementLeft` | Move Element Left | `control alt shift LEFT` | Code |
| `MoveElementRight` | Move Element Right | `control alt shift RIGHT` | Code |
| `Refactorings.QuickListPopupAction` | Refactor This… | `control alt shift T` | Refactor |
| `RenameElement` | Rename… | `shift F6` | Refactor |
| `ChangeSignature` | Change Signature… | `control F6` | Refactor |
| `IntroduceVariable` | Introduce Variable… | `control alt V` | Refactor |
| `IntroduceConstant` | Introduce Constant… | `control alt C` | Refactor |
| `IntroduceField` | Introduce Field… | `control alt F` | Refactor |
| `IntroduceParameter` | Introduce Parameter… | `control alt P` | Refactor |
| `IntroduceParameterObject` | Introduce Parameter Object… | – | Refactor |
| `ExtractMethod` | Extract Method… | `control alt M` | Refactor |
| `ExtractClass` | Extract Delegate… | – | Refactor |
| `ExtractInclude` | Include File… | – | Refactor |
| `ExtractInterface` | Extract Interface… | – | Refactor |
| `ExtractSuperclass` | Extract Superclass… | – | Refactor |
| `ExtractModule` | Extract Module… | – | Refactor |
| `Inline` | Inline… | `control alt N` | Refactor |
| `Move` | Move… | `F6` | Refactor |
| `CopyElement` | Copy… | `F5` | Refactor |
| `SafeDelete` | Safe Delete… | `alt DELETE` | Refactor |
| `MembersPullUp` | Pull Members Up… | – | Refactor |
| `MemberPushDown` | Push Members Down… | – | Refactor |
| `InvertBoolean` | Invert Boolean… | – | Refactor |
| `Run` | Run | `shift F10` | Run |
| `Debug` | Debug | `shift F9` | Run |
| `DebugClass` | Debug Current File | `control shift F9` | Run |
| `RunClass` | Run Current File | `control shift F10` | Run |
| `Rerun` | Rerun | `control F5` | Run |
| `ChooseRunConfiguration` | Run… | `alt shift F10` | Run |
| `ChooseDebugConfiguration` | Debug… | `alt shift F9` | Run |
| `editRunConfigurations` | Edit Configurations… | – | Run |
| `Stop` | Stop | `control F2` | Run |
| `StopBackgroundProcesses` | Stop Background Processes… | `control shift F2` | Run |
| `ShowLiveRunConfigurations` | Show Running List | – | Run |
| `MinimizeCurrentWindow` | Minimize | – | Window |
| `ZoomCurrentWindow` | Zoom | – | Window |
| `MoveWindowBuiltinDisplayAction` | Move to Built-in Display | – | Window |
| `RestoreFactoryDefaultLayout` | Default | – | Window |
| `RestoreDefaultLayout` | Restore Current Layout | `shift F12` | Window |
| `StoreDefaultLayout` | Save Changes in Current Layout | – | Window |
| `StoreNewLayout` | Save Current Layout as New… | – | Window |
| `HideSideWindows` | Hide Side Tool Windows | – | Window |
| `HideBottomWindows` | Hide Bottom Tool Windows | – | Window |
| `PinToolwindowTab` | Pin Active Tool Window Tab | – | Window |
| `DockToolWindow` | Dock | – | Window |
| `TW.CloseOtherTabs` | Close Other Tabs | – | Window |
| `TW.CloseAllTabs` | Close All Tabs | – | Window |
| `TW.SplitRight` | Split Right | – | Window |
| `TW.SplitAndMoveRight` | Split and Move Right | – | Window |
| `TW.SplitDown` | Split Down | – | Window |
| `TW.SplitAndMoveDown` | Split and Move Down | – | Window |
| `TW.Unsplit` | Unsplit | – | Window |
| `TW.MoveToNextSplitter` | Go to Next Splitter | – | Window |
| `TW.MoveToPreviousSplitter` | Go to Previous Splitter | – | Window |
| `ToggleContentUiTypeMode` | Group Tabs | – | Window |
| `ShowContent` | Show List of Tabs | `alt DOWN` | Window |
| `ResizeToolWindowRight` | Stretch to Right | `control alt shift RIGHT` | Window |
| `ResizeToolWindowUp` | Stretch to Top | `control alt shift UP` | Window |
| `ResizeToolWindowDown` | Stretch to Bottom | `control alt shift DOWN` | Window |
| `PinActiveEditorTab` | Pin Active Tab | – | Window |
| `KeepTabOpen` | Keep Tab Open | – | Window |
| `TabList` | Show Hidden Tabs | – | Window |
| `CloseAllEditorsButActive` | Close Other Tabs | – | Window |
| `CloseAllEditors` | Close All Tabs | – | Window |
| `CloseAllUnpinnedEditors` | Close All but Pinned | – | Window |
| `CloseAllToTheLeft` | Close Tabs to the Left | – | Window |
| `CloseAllToTheRight` | Close Tabs to the Right | – | Window |
| `CloseAllReadonly` | Close All Read-Only Tabs | – | Window |
| `ReopenClosedTab` | Reopen Closed Tab | – | Window |
| `SplitVertically` | Split Right | – | Window |
| `MoveTabRight` | Split and Move Right | – | Window |
| `SplitHorizontally` | Split Down | – | Window |
| `MoveTabDown` | Split and Move Down | – | Window |
| `StretchSplitToTop` | Stretch Editor to Top | – | Window |
| `StretchSplitToLeft` | Stretch Editor to Left | – | Window |
| `StretchSplitToBottom` | Stretch Editor to Bottom | – | Window |
| `StretchSplitToRight` | Stretch Editor to Right | – | Window |
| `ChangeSplitOrientation` | Change Splitter Orientation | – | Window |
| `Unsplit` | Unsplit | – | Window |
| `UnsplitAll` | Unsplit All | – | Window |
| `NextSplitter` | Go to Next Splitter | – | Window |
| `PrevSplitter` | Go to Previous Splitter | – | Window |
| `ConfigureEditorTabs` | Configure Editor Tabs… | – | Window |
| `CloseFirstNotification` | Close First | – | Window |
| `CloseAllNotifications` | Close All | – | Window |
| `ShowProcessWindow` | Show | – | Window |
| `AutoShowProcessWindow` | Auto Show | – | Window |
| `NextProjectWindow` | Next Project Window | `control alt CLOSE_BRACKET` | Window |
| `PreviousProjectWindow` | Previous Project Window | `control alt OPEN_BRACKET` | Window |
| `MergeAllWindowsAction` | Merge All Project Windows | – | Window |
| `HelpTopics` | Help | – | Help |
| `OnlineDocAction` | Getting Started | – | Help |
| `Help.JetBrainsTV` | Product on YouTube | – | Help |
| `Help.KeymapReference` | Keyboard Shortcuts PDF | – | Help |
| `TechnicalSupport` | Contact Support… | – | Help |
| `ReportProblem` | Submit a Bug Report… | – | Help |
| `SendFeedback` | Submit Feedback… | – | Help |
| `ShowLog` | Show Log in File Manager | – | Help |
| `CollectZippedLogs` | Collect Logs and Diagnostic Data | – | Help |
| `Performance.ActivityMonitor` | Activity Monitor… | – | Help |
| `Performance.DumpThreads` | Dump Threads | – | Help |
| `LogDebugConfigure` | Debug Log Settings… | – | Help |
| `BrowseSpecialPaths` | Special Files and Folders… | – | Help |
| `CollectTroubleshootingInformation` | Collect Troubleshooting Information | – | Help |
| `ResetWindowsDefenderNotification` | Restart Microsoft Defender Notification | – | Help |
| `performancePlugin.ShowMemoryDialogAction` | Change Memory Settings | – | Help |
| `EditCustomProperties` | Edit Custom Properties… | – | Help |
| `EditCustomVmOptions` | Edit Custom VM Options… | – | Help |
| `DeleteOldAppDirs` | Delete Leftover IDE Directories… | – | Help |
| `CheckForUpdate` | Check for Updates… | – | Help |
| `About` | About | – | Help |
