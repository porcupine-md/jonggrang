use std::collections::HashMap;

pub(super) fn normalize_launch_env(
    env: HashMap<String, String>,
) -> Result<Vec<(String, String)>, (String, String)> {
    use crate::pane::env_scrub::{EnvScrub, KEEP_KEY, REMOVE_KEY};
    let mut normalized = Vec::with_capacity(env.len());
    for (key, value) in env {
        // Reserved keys: patterns of inherited variables to remove / keep.
        if key == REMOVE_KEY || key == KEEP_KEY {
            EnvScrub::validate_reserved(&key, &value).map_err(|e| ("invalid_env".into(), e))?;
            normalized.push((key, value));
            continue;
        }
        if key.is_empty() {
            return Err(("invalid_env".into(), "env key must not be empty".into()));
        }
        if key.contains('=') {
            return Err((
                "invalid_env".into(),
                format!("env key {key} must not contain '='"),
            ));
        }
        if key.contains('\0') {
            return Err((
                "invalid_env".into(),
                "env key must not contain NUL bytes".into(),
            ));
        }
        if value.contains('\0') {
            return Err((
                "invalid_env".into(),
                format!("env value for {key} must not contain NUL bytes"),
            ));
        }
        normalized.push((key, value));
    }
    normalized.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_launch_env_sorts_entries() {
        let env = HashMap::from([
            ("ZED".to_string(), "last".to_string()),
            ("ALPHA".to_string(), "first".to_string()),
        ]);

        assert_eq!(
            normalize_launch_env(env).unwrap(),
            vec![
                ("ALPHA".to_string(), "first".to_string()),
                ("ZED".to_string(), "last".to_string()),
            ]
        );
    }

    #[test]
    fn normalize_launch_env_accepts_valid_removal_patterns_only() {
        let env = HashMap::from([
            ("=remove".to_string(), "*TOKEN* AWS_*".to_string()),
            ("=keep".to_string(), "AWS_REGION".to_string()),
        ]);
        assert_eq!(normalize_launch_env(env).unwrap().len(), 2);
        for (k, v) in [("=remove", "*"), ("=keep", "A;B"), ("=other", "X")] {
            let env = HashMap::from([(k.to_string(), v.to_string())]);
            assert_eq!(
                normalize_launch_env(env).unwrap_err().0,
                "invalid_env",
                "{k}={v}"
            );
        }
    }

    #[test]
    fn normalize_launch_env_rejects_invalid_keys() {
        let env = HashMap::from([("BAD=KEY".to_string(), "value".to_string())]);

        assert_eq!(normalize_launch_env(env).unwrap_err().0, "invalid_env");
    }
}
