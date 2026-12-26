//! keyframes 索引：按名称查 `@keyframes`。

use crate::parser::{Keyframes, Stylesheet};
use std::collections::HashMap;

/// `@keyframes` 名称索引。
///
/// 同名 keyframes 后出现者覆盖先出现者（与 CSS 一致）。
#[derive(Debug, Clone, Default)]
pub struct KeyframeTable {
    frames: Vec<Keyframes>,
    index: HashMap<String, usize>,
}

impl KeyframeTable {
    pub fn from_stylesheet(sheet: &Stylesheet) -> Self {
        let mut frames: Vec<Keyframes> = Vec::with_capacity(sheet.keyframes.len());
        let mut index: HashMap<String, usize> = HashMap::with_capacity(sheet.keyframes.len());
        for kf in &sheet.keyframes {
            match index.get(&kf.name) {
                Some(&i) => frames[i] = kf.clone(),
                None => {
                    index.insert(kf.name.clone(), frames.len());
                    frames.push(kf.clone());
                }
            }
        }
        Self { frames, index }
    }

    pub fn get(&self, name: &str) -> Option<&Keyframes> {
        self.index.get(name).map(|&i| &self.frames[i])
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.frames.iter().map(|k| k.name.as_str())
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_stylesheet;

    #[test]
    fn indexes_by_name_and_last_wins() {
        let (sheet, errors) = parse_stylesheet(
            "@keyframes a { from { opacity: 0 } } @keyframes b { to { opacity: 1 } } @keyframes a { from { opacity: .5 } }",
        );
        assert!(errors.is_empty(), "{errors:?}");
        let table = KeyframeTable::from_stylesheet(&sheet);
        assert_eq!(table.len(), 2);
        assert!(table.get("a").is_some());
        assert!(table.get("missing").is_none());
        let mut names: Vec<&str> = table.names().collect();
        names.sort_unstable();
        assert_eq!(names, vec!["a", "b"]);
        // 同名后出现者覆盖
        assert_eq!(
            crate::util::to_text(&table.get("a").unwrap().blocks[0].declarations[0].value),
            "0.5"
        );
    }
}
