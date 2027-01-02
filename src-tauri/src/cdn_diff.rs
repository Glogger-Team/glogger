/// CDN version diff logic.
///
/// Compares two versions of CDN JSON data files and produces structured diffs
/// at the key level (added/removed/changed entries) and, for changed entries,
/// at the field level (which top-level fields differ).
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use tokio::fs;

use crate::cdn::{DATA_FILES, TRANSLATION_FILES};

// ── Types ────────────────────────────────────────────────────────────────────

/// Per-file summary: how many entries were added, removed, or changed.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct FileDiffSummary {
    pub file_name: String,
    #[specta(type = u32)]
    pub added_count: usize,
    #[specta(type = u32)]
    pub removed_count: usize,
    #[specta(type = u32)]
    pub changed_count: usize,
}

/// A single field-level change within an entry.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct FieldChange {
    pub field: String,
    #[specta(skip)]
    pub old_value: Value,
    #[specta(skip)]
    pub new_value: Value,
}

/// Diff for a single entry (one key in a data file).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct EntryDiff {
    pub key: String,
    /// Human-readable label extracted from Name/InternalName if available.
    pub label: Option<String>,
    /// For changed entries, the fields that differ.
    /// For added/removed entries, this is empty (use `data` instead).
    pub field_changes: Vec<FieldChange>,
    /// The full JSON value (new for added, old for removed, new for changed).
    #[specta(skip)]
    pub data: Option<Value>,
    /// For removed entries, the old JSON value.
    #[specta(skip)]
    pub old_data: Option<Value>,
}

/// Full diff for a single data file.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct FileDiff {
    pub file_name: String,
    pub added: Vec<EntryDiff>,
    pub removed: Vec<EntryDiff>,
    pub changed: Vec<EntryDiff>,
}

// ── Summary computation ──────────────────────────────────────────────────────

/// Compute diff summaries for all DATA_FILES and TRANSLATION_FILES by comparing
/// old_dir vs new_dir. Data files live directly in the dir; translation files
/// live under a `translation/` subdirectory.
pub async fn compute_summary(
    old_dir: &Path,
    new_dir: &Path,
) -> Result<Vec<FileDiffSummary>, String> {
    let mut summaries = Vec::new();

    // Data files: {dir}/{name}.json
    for &name in DATA_FILES {
        let old_path = old_dir.join(format!("{name}.json"));
        let new_path = new_dir.join(format!("{name}.json"));
        summaries.push(summarize_file(name, &old_path, &new_path).await);
    }

    // Translation string files: {dir}/translation/{name}.json
    for &name in TRANSLATION_FILES {
        let old_path = old_dir.join("translation").join(format!("{name}.json"));
        let new_path = new_dir.join("translation").join(format!("{name}.json"));
        summaries.push(summarize_file(name, &old_path, &new_path).await);
    }

    Ok(summaries)
}

/// Compute add/remove/change counts for a single JSON file pair.
async fn summarize_file(name: &str, old_path: &Path, new_path: &Path) -> FileDiffSummary {
    // If either file is missing, report zero changes
    if !old_path.exists() || !new_path.exists() {
        return FileDiffSummary {
            file_name: name.to_string(),
            added_count: 0,
            removed_count: 0,
            changed_count: 0,
        };
    }

    let (old_map, new_map) = match (
        load_json_keys(old_path).await,
        load_json_keys(new_path).await,
    ) {
        (Ok(o), Ok(n)) => (o, n),
        _ => {
            return FileDiffSummary {
                file_name: name.to_string(),
                added_count: 0,
                removed_count: 0,
                changed_count: 0,
            };
        }
    };

    let mut added = 0usize;
    let mut removed = 0usize;
    let mut changed = 0usize;

    for (key, new_val) in &new_map {
        match old_map.get(key) {
            None => added += 1,
            Some(old_val) => {
                if old_val != new_val {
                    changed += 1;
                }
            }
        }
    }

    for key in old_map.keys() {
        if !new_map.contains_key(key) {
            removed += 1;
        }
    }

    FileDiffSummary {
        file_name: name.to_string(),
        added_count: added,
        removed_count: removed,
        changed_count: changed,
    }
}

// ── File-level diff ──────────────────────────────────────────────────────────

/// Compute a detailed diff for a single data or translation file.
pub async fn compute_file_diff(
    file_name: &str,
    old_dir: &Path,
    new_dir: &Path,
) -> Result<FileDiff, String> {
    let is_translation = TRANSLATION_FILES.contains(&file_name);
    let sub = if is_translation { "translation/" } else { "" };
    let old_path = old_dir.join(format!("{sub}{file_name}.json"));
    let new_path = new_dir.join(format!("{sub}{file_name}.json"));

    let old_map = load_json_keys(&old_path).await?;
    let new_map = load_json_keys(&new_path).await?;

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();

    // Added and changed
    for (key, new_val) in &new_map {
        match old_map.get(key) {
            None => {
                added.push(EntryDiff {
                    key: key.clone(),
                    label: extract_label(new_val),
                    field_changes: Vec::new(),
                    data: Some(new_val.clone()),
                    old_data: None,
                });
            }
            Some(old_val) => {
                if old_val != new_val {
                    let field_changes = diff_top_level_fields(old_val, new_val);
                    changed.push(EntryDiff {
                        key: key.clone(),
                        label: extract_label(new_val),
                        field_changes,
                        data: Some(new_val.clone()),
                        old_data: Some(old_val.clone()),
                    });
                }
            }
        }
    }

    // Removed
    for (key, old_val) in &old_map {
        if !new_map.contains_key(key) {
            removed.push(EntryDiff {
                key: key.clone(),
                label: extract_label(old_val),
                field_changes: Vec::new(),
                data: None,
                old_data: Some(old_val.clone()),
            });
        }
    }

    // Sort for stable output
    added.sort_by(|a, b| a.key.cmp(&b.key));
    removed.sort_by(|a, b| a.key.cmp(&b.key));
    changed.sort_by(|a, b| a.key.cmp(&b.key));

    Ok(FileDiff {
        file_name: file_name.to_string(),
        added,
        removed,
        changed,
    })
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Load a JSON file and return its top-level keys as a BTreeMap.
/// Most CDN data files are objects like `{ "Item_12345": { ... }, ... }`.
/// Some (abilitykeywords, abilitydynamicdots, etc.) are arrays — for those
/// we use the array index as the key.
async fn load_json_keys(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    let bytes = fs::read(path)
        .await
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;

    let val: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;

    match val {
        Value::Object(map) => Ok(map.into_iter().collect()),
        Value::Array(arr) => Ok(arr
            .into_iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect()),
        _ => Err(format!(
            "{} is neither a JSON object nor array",
            path.display()
        )),
    }
}

/// Try to extract a human-readable label from a JSON entry.
/// Checks common PG CDN fields: Name, InternalName, DisplayName.
fn extract_label(val: &Value) -> Option<String> {
    for field in &["Name", "InternalName", "DisplayName"] {
        if let Some(Value::String(s)) = val.get(field)
            && !s.is_empty()
        {
            return Some(s.clone());
        }
    }
    None
}

/// Compare two JSON values at the top level and return which fields differ.
fn diff_top_level_fields(old: &Value, new: &Value) -> Vec<FieldChange> {
    let empty = Map::new();
    let old_obj = old.as_object().unwrap_or(&empty);
    let new_obj = new.as_object().unwrap_or(&empty);
    let mut changes = Vec::new();

    // Fields in new that differ from old
    for (key, new_val) in new_obj {
        let old_val = old_obj.get(key).unwrap_or(&Value::Null);
        if old_val != new_val {
            changes.push(FieldChange {
                field: key.clone(),
                old_value: old_val.clone(),
                new_value: new_val.clone(),
            });
        }
    }

    // Fields removed in new
    for (key, old_val) in old_obj {
        if !new_obj.contains_key(key) {
            changes.push(FieldChange {
                field: key.clone(),
                old_value: old_val.clone(),
                new_value: Value::Null,
            });
        }
    }

    changes.sort_by(|a, b| a.field.cmp(&b.field));
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "cdn_diff_{prefix}_{}_{}_{}",
                std::process::id(),
                nanos,
                n
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write(&self, rel: &str, contents: &str) {
            let path = self.path.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create parent dir");
            }
            std::fs::write(path, contents).expect("write fixture");
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        tokio::runtime::Runtime::new()
            .expect("tokio runtime")
            .block_on(fut)
    }

    #[test]
    fn compute_summary_counts_file_changes_and_skips_unusable_files() {
        let old = TempDirGuard::new("summary_old");
        let new = TempDirGuard::new("summary_new");

        old.write(
            "items.json",
            &json!({
                "Item_1": {"Name": "Apple", "Value": 1},
                "Item_2": {"Name": "Removed"},
                "Item_3": {"Name": "Old", "Value": 1},
                "Item_4": {"Name": "Same"}
            })
            .to_string(),
        );
        new.write(
            "items.json",
            &json!({
                "Item_1": {"Name": "Apple", "Value": 1},
                "Item_3": {"Name": "Old", "Value": 2},
                "Item_4": {"Name": "Same"},
                "Item_5": {"Name": "Added"}
            })
            .to_string(),
        );

        old.write(
            "translation/strings_items.json",
            r#"{"a":"one","b":"two","c":"three"}"#,
        );
        new.write(
            "translation/strings_items.json",
            r#"{"a":"one","b":"deux","d":"four"}"#,
        );

        // Array files use the array index as the map key.
        old.write("abilitykeywords.json", r#"["a","b","keep"]"#);
        new.write("abilitykeywords.json", r#"["a","changed","keep","extra"]"#);
        old.write("abilitydynamicdots.json", r#"["x","y"]"#);
        new.write("abilitydynamicdots.json", r#"["x"]"#);

        // Missing counterpart -> zero changes.
        old.write("quests.json", r#"{"Quest_1":{"Name":"Only Old"}}"#);

        // Malformed JSON -> zero changes.
        old.write("skills.json", "{ not json");
        new.write("skills.json", r#"{"Skill_1":{"Name":"Sword"}}"#);

        // Neither object nor array -> zero changes.
        old.write("abilities.json", r#""scalar""#);
        new.write("abilities.json", r#"{"Ability_1":{"Name":"Strike"}}"#);

        let summaries = block_on(compute_summary(old.path(), new.path())).expect("compute summary");
        assert_eq!(summaries.len(), DATA_FILES.len() + TRANSLATION_FILES.len());

        let items = summaries
            .iter()
            .find(|s| s.file_name == "items")
            .expect("items summary");
        assert_eq!(
            (items.added_count, items.removed_count, items.changed_count),
            (1, 1, 1)
        );

        let strings = summaries
            .iter()
            .find(|s| s.file_name == "strings_items")
            .expect("strings_items summary");
        assert_eq!(
            (
                strings.added_count,
                strings.removed_count,
                strings.changed_count
            ),
            (1, 1, 1)
        );

        let keywords = summaries
            .iter()
            .find(|s| s.file_name == "abilitykeywords")
            .expect("abilitykeywords summary");
        assert_eq!(
            (
                keywords.added_count,
                keywords.removed_count,
                keywords.changed_count
            ),
            (1, 0, 1)
        );

        let dots = summaries
            .iter()
            .find(|s| s.file_name == "abilitydynamicdots")
            .expect("abilitydynamicdots summary");
        assert_eq!(
            (dots.added_count, dots.removed_count, dots.changed_count),
            (0, 1, 0)
        );

        for name in ["quests", "skills", "abilities", "recipes"] {
            let zero = summaries
                .iter()
                .find(|s| s.file_name == name)
                .unwrap_or_else(|| panic!("missing summary for {name}"));
            assert_eq!(
                (zero.added_count, zero.removed_count, zero.changed_count),
                (0, 0, 0),
                "{name} should report zero counts"
            );
        }
    }

    #[test]
    fn compute_file_diff_reports_sorted_added_removed_changed_entries() {
        let old = TempDirGuard::new("file_old");
        let new = TempDirGuard::new("file_new");

        old.write(
            "items.json",
            &json!({
                "Item_B": {
                    "Name": "Removed Blade",
                    "InternalName": "RemovedBlade",
                    "DisplayName": "Display",
                    "Value": 10
                },
                "Item_A": {
                    "Name": "Changed Apple",
                    "Value": 1,
                    "Nested": {"a": [1, 2]}
                },
                "Item_C": {
                    "Name": "Same",
                    "Nested": {"a": [1, 2]}
                }
            })
            .to_string(),
        );
        new.write(
            "items.json",
            &json!({
                "Item_Z": {"Name": "Added Z", "Value": 5},
                "Item_M": {
                    "InternalName": "Added M",
                    "DisplayName": "Added M Display"
                },
                "Item_A": {
                    "Name": "Changed Apple",
                    "Value": 2,
                    "Nested": {"a": [1, 3]},
                    "NewField": true
                },
                "Item_C": {
                    "Name": "Same",
                    "Nested": {"a": [1, 2]}
                }
            })
            .to_string(),
        );

        let diff = block_on(compute_file_diff("items", old.path(), new.path())).expect("file diff");
        assert_eq!(diff.file_name, "items");

        let added_keys: Vec<&str> = diff.added.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(added_keys, ["Item_M", "Item_Z"]);
        assert_eq!(diff.added[0].label.as_deref(), Some("Added M"));
        assert!(diff.added[0].field_changes.is_empty());
        assert_eq!(
            diff.added[0].data,
            Some(json!({"InternalName": "Added M", "DisplayName": "Added M Display"}))
        );
        assert_eq!(diff.added[0].old_data, None);
        assert_eq!(diff.added[1].label.as_deref(), Some("Added Z"));
        assert_eq!(
            diff.added[1].data,
            Some(json!({"Name": "Added Z", "Value": 5}))
        );

        let removed_keys: Vec<&str> = diff.removed.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(removed_keys, ["Item_B"]);
        assert_eq!(diff.removed[0].label.as_deref(), Some("Removed Blade"));
        assert!(diff.removed[0].field_changes.is_empty());
        assert_eq!(diff.removed[0].data, None);
        assert_eq!(
            diff.removed[0].old_data,
            Some(json!({
                "Name": "Removed Blade",
                "InternalName": "RemovedBlade",
                "DisplayName": "Display",
                "Value": 10
            }))
        );

        let changed_keys: Vec<&str> = diff.changed.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(changed_keys, ["Item_A"]);
        let changed = &diff.changed[0];
        assert_eq!(changed.label.as_deref(), Some("Changed Apple"));
        assert_eq!(
            changed.old_data,
            Some(json!({
                "Name": "Changed Apple",
                "Value": 1,
                "Nested": {"a": [1, 2]}
            }))
        );
        assert_eq!(
            changed.data,
            Some(json!({
                "Name": "Changed Apple",
                "Value": 2,
                "Nested": {"a": [1, 3]},
                "NewField": true
            }))
        );
        let fields: Vec<&str> = changed
            .field_changes
            .iter()
            .map(|c| c.field.as_str())
            .collect();
        assert_eq!(fields, ["Nested", "NewField", "Value"]);
        assert_eq!(changed.field_changes[0].old_value, json!({"a": [1, 2]}));
        assert_eq!(changed.field_changes[0].new_value, json!({"a": [1, 3]}));
        assert_eq!(changed.field_changes[1].old_value, Value::Null);
        assert_eq!(changed.field_changes[1].new_value, json!(true));
        assert_eq!(changed.field_changes[2].old_value, json!(1));
        assert_eq!(changed.field_changes[2].new_value, json!(2));
    }

    #[test]
    fn compute_file_diff_reads_translation_subdir_and_array_keys() {
        let old = TempDirGuard::new("translation_old");
        let new = TempDirGuard::new("translation_new");

        old.write(
            "translation/strings_items.json",
            r#"{"key_b":"Old","key_a":"Same","key_removed":"Gone"}"#,
        );
        new.write(
            "translation/strings_items.json",
            r#"{"key_a":"Same","key_b":"New","key_added":"Added"}"#,
        );
        old.write("abilitykeywords.json", r#"["z","b","keep","removed"]"#);
        new.write(
            "abilitykeywords.json",
            r#"["z","b","keep","changed","added"]"#,
        );
        old.write("abilitydynamicdots.json", r#"["a","b","c"]"#);
        new.write("abilitydynamicdots.json", r#"["a"]"#);

        let strings = block_on(compute_file_diff("strings_items", old.path(), new.path()))
            .expect("translation diff");
        assert_eq!(strings.added.len(), 1);
        assert_eq!(strings.added[0].key, "key_added");
        assert_eq!(strings.added[0].label, None);
        assert!(strings.added[0].field_changes.is_empty());
        assert_eq!(strings.added[0].data, Some(json!("Added")));
        assert_eq!(strings.removed.len(), 1);
        assert_eq!(strings.removed[0].key, "key_removed");
        assert_eq!(strings.removed[0].label, None);
        assert_eq!(strings.removed[0].old_data, Some(json!("Gone")));
        assert_eq!(strings.changed.len(), 1);
        assert_eq!(strings.changed[0].key, "key_b");
        assert_eq!(strings.changed[0].label, None);
        assert!(strings.changed[0].field_changes.is_empty());
        assert_eq!(strings.changed[0].old_data, Some(json!("Old")));
        assert_eq!(strings.changed[0].data, Some(json!("New")));

        let keywords = block_on(compute_file_diff("abilitykeywords", old.path(), new.path()))
            .expect("array diff with addition");
        assert_eq!(keywords.added.len(), 1);
        assert_eq!(keywords.added[0].key, "4");
        assert_eq!(keywords.added[0].label, None);
        assert!(keywords.added[0].field_changes.is_empty());
        assert_eq!(keywords.added[0].data, Some(json!("added")));
        assert!(keywords.removed.is_empty());
        assert_eq!(keywords.changed.len(), 1);
        assert_eq!(keywords.changed[0].key, "3");
        assert!(keywords.changed[0].field_changes.is_empty());
        assert_eq!(keywords.changed[0].old_data, Some(json!("removed")));
        assert_eq!(keywords.changed[0].data, Some(json!("changed")));

        let dots = block_on(compute_file_diff(
            "abilitydynamicdots",
            old.path(),
            new.path(),
        ))
        .expect("array diff with removals");
        assert!(dots.added.is_empty());
        assert!(dots.changed.is_empty());
        let removed_keys: Vec<&str> = dots.removed.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(removed_keys, ["1", "2"]);
        assert_eq!(dots.removed[0].old_data, Some(json!("b")));
        assert_eq!(dots.removed[1].old_data, Some(json!("c")));
    }

    #[test]
    fn compute_file_diff_errors_on_missing_malformed_or_scalar_files() {
        let old = TempDirGuard::new("errors_old");
        let new = TempDirGuard::new("errors_new");

        new.write("items.json", "{}");
        let err = block_on(compute_file_diff("items", old.path(), new.path())).unwrap_err();
        assert!(err.contains("Failed to read"), "{err}");
        assert!(err.contains("items.json"), "{err}");

        old.write("items.json", "{ nope");
        let err = block_on(compute_file_diff("items", old.path(), new.path())).unwrap_err();
        assert!(err.contains("Failed to parse"), "{err}");

        old.write("items.json", r#""just a string""#);
        new.write("items.json", "{}");
        let err = block_on(compute_file_diff("items", old.path(), new.path())).unwrap_err();
        assert!(err.contains("is neither a JSON object nor array"), "{err}");

        old.write("quests.json", "{}");
        let err = block_on(compute_file_diff("quests", old.path(), new.path())).unwrap_err();
        assert!(err.contains("Failed to read"), "{err}");
        assert!(err.contains("quests.json"), "{err}");
    }

    #[test]
    fn load_json_keys_treats_objects_as_keys_and_arrays_as_indices() {
        let dir = TempDirGuard::new("load_json");
        dir.write("obj.json", r#"{"b":1,"a":2}"#);
        dir.write("arr.json", r#"["x","y"]"#);
        dir.write("null.json", "null");

        let obj = block_on(load_json_keys(&dir.path().join("obj.json"))).expect("object keys");
        let obj_keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        assert_eq!(obj_keys, ["a", "b"]);
        assert_eq!(obj.get("a"), Some(&json!(2)));

        let arr = block_on(load_json_keys(&dir.path().join("arr.json"))).expect("array keys");
        let arr_keys: Vec<&str> = arr.keys().map(String::as_str).collect();
        assert_eq!(arr_keys, ["0", "1"]);
        assert_eq!(arr.get("0"), Some(&json!("x")));
        assert_eq!(arr.get("1"), Some(&json!("y")));

        let err = block_on(load_json_keys(&dir.path().join("null.json"))).unwrap_err();
        assert!(err.contains("is neither a JSON object nor array"), "{err}");
    }

    #[test]
    fn extract_label_uses_first_nonempty_string_field() {
        assert_eq!(
            extract_label(&json!({
                "Name": "Apple",
                "InternalName": "AppleInternal",
                "DisplayName": "AppleDisplay"
            }))
            .as_deref(),
            Some("Apple")
        );
        assert_eq!(
            extract_label(&json!({
                "Name": "",
                "InternalName": "Internal",
                "DisplayName": "Display"
            }))
            .as_deref(),
            Some("Internal")
        );
        assert_eq!(
            extract_label(&json!({
                "Name": 42,
                "InternalName": null,
                "DisplayName": "Display"
            }))
            .as_deref(),
            Some("Display")
        );
        assert_eq!(
            extract_label(&json!({"Name": "", "InternalName": "", "DisplayName": ""})),
            None
        );
        assert_eq!(extract_label(&json!({"Other": "x"})), None);
        assert_eq!(extract_label(&json!(["Name", "Apple"])), None);
        assert_eq!(extract_label(&json!("Apple")), None);
    }

    #[test]
    fn diff_top_level_fields_reports_sorted_changes_and_handles_non_objects() {
        let old = json!({
            "b": 1,
            "a": {"nested": [1, 2]},
            "removed": "x",
            "same": true,
            "null_field": null,
            "nested_equal": {"map": [1, 2]}
        });
        let new = json!({
            "b": 2,
            "a": {"nested": [1, 3]},
            "added": "y",
            "same": true,
            "null_field": null,
            "nested_equal": {"map": [1, 2]}
        });
        let changes = diff_top_level_fields(&old, &new);
        let fields: Vec<&str> = changes.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(fields, ["a", "added", "b", "removed"]);
        assert_eq!(changes[0].old_value, json!({"nested": [1, 2]}));
        assert_eq!(changes[0].new_value, json!({"nested": [1, 3]}));
        assert_eq!(changes[1].old_value, Value::Null);
        assert_eq!(changes[1].new_value, json!("y"));
        assert_eq!(changes[2].old_value, json!(1));
        assert_eq!(changes[2].new_value, json!(2));
        assert_eq!(changes[3].old_value, json!("x"));
        assert_eq!(changes[3].new_value, Value::Null);

        // Old-only key alphabetically before a changed/added key proves the
        // explicit sort actually orders removed fields into the output.
        let sorted_old = json!({"a_removed": 1, "z": 1});
        let sorted_new = json!({"z": 2, "z_added": 1});
        let sorted_fields: Vec<String> = diff_top_level_fields(&sorted_old, &sorted_new)
            .into_iter()
            .map(|c| c.field)
            .collect();
        assert_eq!(sorted_fields, ["a_removed", "z", "z_added"]);

        // Identical nested arrays/maps and nulls produce no changes.
        assert!(diff_top_level_fields(&old, &old).is_empty());
        // Two scalars have no top-level fields to compare.
        assert!(diff_top_level_fields(&json!("old"), &json!("new")).is_empty());

        // An object changing to/from a scalar collapses the non-object side to {}.
        let object = json!({"Name": "Item", "Value": 1});
        let scalar = json!("flat");
        let to_scalar = diff_top_level_fields(&object, &scalar);
        let to_scalar_fields: Vec<&str> = to_scalar.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(to_scalar_fields, ["Name", "Value"]);
        assert!(to_scalar.iter().all(|c| c.new_value == Value::Null));

        let from_scalar = diff_top_level_fields(&scalar, &object);
        let from_scalar_fields: Vec<&str> = from_scalar.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(from_scalar_fields, ["Name", "Value"]);
        assert!(from_scalar.iter().all(|c| c.old_value == Value::Null));
    }
}
