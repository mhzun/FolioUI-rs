//! 规则索引：按主体类名分桶，避免每个元素都遍历全部规则。

use folio_css::Rule;
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct RuleIndex {
    by_class: HashMap<String, Vec<u32>>,
    universal: Vec<u32>,
}

impl RuleIndex {
    pub fn new(rules: &[Rule]) -> Self {
        let mut index = Self::default();
        for (i, rule) in rules.iter().enumerate() {
            let i = i as u32;
            let mut keyed: Vec<&str> = Vec::new();
            let mut any_universal = false;
            for selector in &rule.selectors {
                match selector.bucket_key() {
                    Some(key) => {
                        if !keyed.contains(&key) {
                            keyed.push(key);
                        }
                    }
                    None => any_universal = true,
                }
            }
            if any_universal {
                index.universal.push(i);
            }
            for key in keyed {
                index.by_class.entry(key.to_string()).or_default().push(i);
            }
        }
        index
    }

    /// 元素可能命中的规则下标（升序、去重）。
    pub fn candidates(&self, classes: &[String]) -> Vec<u32> {
        let mut out: Vec<u32> = self.universal.clone();
        for class in classes {
            if let Some(list) = self.by_class.get(class) {
                out.extend_from_slice(list);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_css::parse_stylesheet;

    #[test]
    fn buckets_by_rightmost_class() {
        let (sheet, _) = parse_stylesheet(
            ".a { color: red } .b .c { color: red } input { color: red } .d, input { color: red }",
        );
        let index = RuleIndex::new(&sheet.rules);
        // 通用桶（规则 2 `input`、规则 3 的 `input` 分支）对任何元素都可能命中
        assert_eq!(index.candidates(&["a".to_string()]), vec![0, 2, 3]);
        assert_eq!(index.candidates(&["c".to_string()]), vec![1, 2, 3]);
        // 无类名元素只看通用桶
        assert_eq!(index.candidates(&[]), vec![2, 3]);
        // 多类名元素合并多个桶
        assert_eq!(
            index.candidates(&["a".to_string(), "c".to_string()]),
            vec![0, 1, 2, 3]
        );
    }
}
