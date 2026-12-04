//! The `use` import a completed class still needs.
//!
//! The language server sends imports itself, except (observed with `phpantom_lsp` 1.1.0) when the
//! class is in a sub-namespace of the file's namespace: then it inserts the short name only, which
//! does not resolve. This fills that gap. The file is read line by line, not parsed: only the
//! `namespace` and `use` statements before the first declaration matter.

use phpr_lsp::{AdditionalEdit, CompletionItem};

/// What has to change so that a completed class resolves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportFix {
    /// The text to insert instead of the item's.
    pub(crate) insert: String,
    /// The caret position in `insert`, in chars.
    pub(crate) caret: usize,
    /// The `use` line to add, if one can be added.
    pub(crate) edit: Option<AdditionalEdit>,
}

/// `CompletionItemKind`s of classes, interfaces, enums and structs.
const CLASS_KINDS: [u32; 4] = [7, 8, 13, 22];

/// One imported name.
struct Import {
    fqn: String,
    alias: String,
    /// The line of the statement; `None` for group imports, which are not used for sorting.
    line: Option<usize>,
}

/// The `namespace` and `use` statements in front of the caret.
#[derive(Default)]
struct Header {
    namespace: String,
    namespace_line: Option<usize>,
    imports: Vec<Import>,
    /// The line after the last `use` statement.
    after_imports: Option<usize>,
}

fn short_name(fqn: &str) -> &str {
    fqn.rsplit('\\').next().unwrap_or(fqn)
}

fn header(text: &str, caret_line: usize) -> Header {
    let mut header = Header::default();
    for (number, line) in text.lines().enumerate().take(caret_line + 1) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("namespace ") {
            let name = rest.split([';', '{']).next().unwrap_or_default().trim();
            header = Header {
                namespace: name.to_owned(),
                namespace_line: Some(number),
                ..Header::default()
            };
        } else if let Some(rest) = line.strip_prefix("use ") {
            // The statement being typed is not an import yet.
            if number == caret_line {
                continue;
            }
            header.after_imports = Some(number + 1);
            read_use(rest, number, &mut header.imports);
        } else if ["class ", "interface ", "trait ", "enum ", "function "]
            .iter()
            .any(|word| line.starts_with(word))
            || line.starts_with("final ")
            || line.starts_with("abstract ")
            || line.starts_with("readonly ")
        {
            // A `use` inside a declaration is a trait or a closure, not an import.
            break;
        }
    }
    header
}

fn read_use(statement: &str, line: usize, imports: &mut Vec<Import>) {
    if statement.starts_with("function ") || statement.starts_with("const ") {
        return;
    }
    let statement = statement.split(';').next().unwrap_or_default().trim();
    let (prefix, names, line) = match statement.split_once('{') {
        Some((prefix, group)) => (prefix.trim(), group.trim_end_matches('}'), None),
        None => ("", statement, Some(line)),
    };
    for part in names.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (name, alias) = match part.split_once(" as ") {
            Some((name, alias)) => (name.trim(), Some(alias.trim())),
            None => (part, None),
        };
        let fqn = format!("{prefix}{}", name.trim_start_matches('\\'));
        let alias = alias.unwrap_or_else(|| short_name(&fqn)).to_owned();
        imports.push(Import { fqn, alias, line });
    }
}

/// Where the `use` line for `fqn` goes: sorted among the existing ones, else behind them, else
/// below the namespace.
fn use_edit(text: &str, header: &Header, fqn: &str) -> Option<AdditionalEdit> {
    let statement = format!("use {fqn};\n");
    let sorted = header
        .imports
        .iter()
        .filter(|import| import.fqn.to_lowercase() > fqn.to_lowercase())
        .find_map(|import| import.line);
    let (line, new_text) = match sorted.or(header.after_imports) {
        Some(line) => (line, statement),
        None => {
            let namespace = header.namespace_line?;
            let blank = |number| {
                text.lines()
                    .nth(number)
                    .is_some_and(|l| l.trim().is_empty())
            };
            if blank(namespace + 1) {
                (namespace + 2, format!("{statement}\n"))
            } else {
                (namespace + 1, format!("\n{statement}\n"))
            }
        }
    };
    let position = (u32::try_from(line).ok()?, 0);
    Some(AdditionalEdit {
        start: position,
        end: position,
        text: new_text,
    })
}

/// The fix for completing `item` on `caret_line` of `text`, or `None` if it resolves as it is.
pub(crate) fn missing_import(
    text: &str,
    caret_line: usize,
    item: &CompletionItem,
) -> Option<ImportFix> {
    if !CLASS_KINDS.contains(&item.kind) || !item.additional.is_empty() {
        return None;
    }
    let fqn = item.type_text.trim_start_matches('\\');
    let (namespace, name) = fqn.rsplit_once('\\')?;
    // Anything else than the plain short name (a qualified name, an alias) is left alone.
    let rest = item.insert.strip_prefix(name)?;
    if rest
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\\')
    {
        return None;
    }
    let header = header(text, caret_line);
    let line = text
        .lines()
        .nth(caret_line)
        .unwrap_or_default()
        .trim_start();
    if header.namespace.eq_ignore_ascii_case(namespace) || line.starts_with("use ") {
        return None;
    }
    if let Some(import) = header
        .imports
        .iter()
        .find(|import| import.alias.eq_ignore_ascii_case(name))
    {
        if import.fqn.eq_ignore_ascii_case(fqn) {
            return None;
        }
        // Another class has the name: write the full name instead.
        let insert = format!("\\{fqn}{rest}");
        let added = insert.chars().count() - item.insert.chars().count();
        return Some(ImportFix {
            insert,
            caret: item.caret + added,
            edit: None,
        });
    }
    Some(ImportFix {
        insert: item.insert.clone(),
        caret: item.caret,
        edit: Some(use_edit(text, &header, fqn)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(fqn: &str) -> CompletionItem {
        let name = short_name(fqn);
        CompletionItem {
            label: name.to_owned(),
            type_text: fqn.to_owned(),
            origin: String::new(),
            kind: 7,
            filter_text: name.to_owned(),
            start: None,
            insert: format!("{name}()"),
            caret: name.len() + 2,
            additional: Vec::new(),
        }
    }

    /// Applies the `use` line to the text.
    fn applied(text: &str, fqn: &str) -> String {
        let caret_line = text.lines().count() - 1;
        let fix = missing_import(text, caret_line, &item(fqn)).unwrap();
        let edit = fix.edit.unwrap();
        let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
        lines.insert(edit.start.0 as usize, &edit.text);
        lines.concat()
    }

    #[test]
    fn adds_the_import_below_the_namespace() {
        assert_eq!(
            applied("<?php\nnamespace App;\n\n$x = new Pa\n", r"App\Model\Pa"),
            "<?php\nnamespace App;\n\nuse App\\Model\\Pa;\n\n$x = new Pa\n"
        );
        assert_eq!(
            applied("<?php\nnamespace App;\n$x = new Pa\n", r"App\Model\Pa"),
            "<?php\nnamespace App;\n\nuse App\\Model\\Pa;\n\n$x = new Pa\n"
        );
    }

    #[test]
    fn keeps_the_imports_sorted() {
        let text = "<?php\nnamespace App;\n\nuse App\\A\\One;\nuse Zed\\Two;\n\nnew Pa\n";
        assert!(applied(text, r"App\Model\Pa").contains("One;\nuse App\\Model\\Pa;\nuse Zed"));
        assert!(applied(text, r"Zzz\Pa").contains("Two;\nuse Zzz\\Pa;\n\nnew"));
        assert!(applied(text, r"Aaa\Pa").contains("\n\nuse Aaa\\Pa;\nuse App\\A"));
    }

    #[test]
    fn trait_uses_are_not_imports() {
        let text = "<?php\nnamespace App;\n\nclass C {\n    use SomeTrait;\n    new Pa\n";
        assert!(applied(text, r"App\M\Pa").starts_with("<?php\nnamespace App;\n\nuse App\\M\\Pa;"));
    }

    #[test]
    fn leaves_resolving_names_alone() {
        let none = |text: &str, item: &CompletionItem| {
            assert_eq!(
                missing_import(text, text.lines().count() - 1, item),
                None,
                "{text}"
            );
        };
        let pa = item(r"App\Model\Pa");
        none("<?php\nnamespace App\\Model;\nnew Pa\n", &pa);
        none("<?php\nnamespace App;\nuse App\\Model\\Pa;\nnew Pa\n", &pa);
        none(
            "<?php\nnamespace App;\nuse App\\Model\\{Other, Pa};\nnew Pa\n",
            &pa,
        );
        none("<?php\nnamespace App;\nuse App\\Model\\Pa\n", &pa);
        none("<?php\nnew Da\n", &item("DateTime"));
        let mut served = pa.clone();
        served.additional.push(AdditionalEdit {
            start: (0, 0),
            end: (0, 0),
            text: String::new(),
        });
        none("<?php\nnamespace App;\nnew Pa\n", &served);
        let mut qualified = pa.clone();
        qualified.insert = r"\App\Model\Pa()".to_owned();
        none("<?php\nnamespace App;\nnew Pa\n", &qualified);
        let mut function = pa;
        function.kind = 3;
        none("<?php\nnamespace App;\nPa\n", &function);
    }

    #[test]
    fn writes_the_full_name_on_a_clash() {
        let text = "<?php\nnamespace App;\nuse Other\\Pa;\nnew Pa\n";
        let fix = missing_import(text, 3, &item(r"App\Model\Pa")).unwrap();
        assert_eq!(fix.insert, r"\App\Model\Pa()");
        assert_eq!(fix.caret, fix.insert.len());
        assert_eq!(fix.edit, None);
    }
}
