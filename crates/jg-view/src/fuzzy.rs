//! Fuzzy file-name matching for the finder (`Ctrl+P`): a subsequence match
//! scored for consecutive runs, segment starts and matches in the file name.

/// Score `cand` against `query` (case-insensitive); `None` when the query is
/// not a subsequence. Returns the matched character positions too.
pub fn score(query: &str, cand: &str) -> Option<(i64, Vec<usize>)> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let c: Vec<char> = cand.chars().collect();
    let lc: Vec<char> = c
        .iter()
        .map(|ch| ch.to_lowercase().next().unwrap_or(*ch))
        .collect();
    let base = cand.rfind('/').map_or(0, |i| cand[..i].chars().count() + 1);
    let attempt = |from: usize| -> Option<(i64, Vec<usize>)> {
        let mut pos = Vec::with_capacity(q.len());
        let mut qi = 0;
        let mut i = from;
        while i < lc.len() && qi < q.len() {
            if lc[i] == q[qi] {
                pos.push(i);
                qi += 1;
            }
            i += 1;
        }
        if qi < q.len() {
            return None;
        }
        let mut s: i64 = 0;
        for (k, &p) in pos.iter().enumerate() {
            s += 1;
            if k > 0 && pos[k - 1] + 1 == p {
                s += 6;
            }
            let prev = if p == 0 { '/' } else { c[p - 1] };
            if matches!(prev, '/' | '_' | '-' | '.' | ' ') {
                s += 8;
            } else if c[p].is_uppercase() && prev.is_lowercase() {
                s += 4;
            }
            if p >= base {
                s += 3;
            }
        }
        s -= (c.len() as i64) / 8;
        s -= (pos[0] as i64).min(20) / 4;
        Some((s, pos))
    };
    // Try each start position of the first query character (bounded) and
    // keep the best-scoring alignment.
    let starts = lc
        .iter()
        .enumerate()
        .filter(|(_, ch)| **ch == q[0])
        .map(|(i, _)| i)
        .take(16);
    starts
        .filter_map(attempt)
        .max_by_key(|(s, p)| (*s, std::cmp::Reverse(p[0])))
}

/// Best matches first (ties: shorter path, then alphabetical), at most `limit`.
pub fn rank(query: &str, cands: &[String], limit: usize) -> Vec<(usize, Vec<usize>)> {
    let mut v: Vec<(i64, usize, Vec<usize>)> = cands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| score(query, c).map(|(s, p)| (s, i, p)))
        .collect();
    v.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| cands[a.1].len().cmp(&cands[b.1].len()))
            .then_with(|| cands[a.1].cmp(&cands[b.1]))
    });
    v.truncate(limit);
    v.into_iter().map(|(_, i, p)| (i, p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_name_matches_first() {
        let c: Vec<String> = [
            "crates/jg-cli/src/main.rs",
            "crates/jg-view/src/markdown.rs",
            "README.md",
            "docs/mad/arm.txt",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let r = rank("md", &c, 10);
        assert_eq!(c[r[0].0], "README.md");
        let r = rank("markdown", &c, 10);
        assert_eq!(r.len(), 1);
        assert_eq!(c[r[0].0], "crates/jg-view/src/markdown.rs");
        let r = rank("main", &c, 10);
        assert_eq!(c[r[0].0], "crates/jg-cli/src/main.rs");
        assert!(score("zz", "abc").is_none());
        assert_eq!(rank("", &c, 2).len(), 2);
    }
}
