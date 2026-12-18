// label.rs: the `bg` label value (contract: plugins/herdr/README.md, "Label contract").
use serde_json::{json, Value};

use crate::util::{js_number, num_value, to_json, Obj};

fn build(at: f64, w: f64, tasks: &[Value], crons: &[Value], trunc: bool) -> Value {
    let mut o = Obj::new();
    o.insert("v".into(), json!(1));
    o.insert("at".into(), num_value(at));
    o.insert("w".into(), num_value(w));
    o.insert("tasks".into(), Value::Array(tasks.to_vec()));
    o.insert("crons".into(), Value::Array(crons.to_vec()));
    if trunc {
        o.insert("truncated".into(), json!(true));
    }
    Value::Object(o)
}

fn bytes(v: &Value) -> usize {
    to_json(v).len()
}

/// Build the label value from normalized tasks and crons; "" when there is nothing (the caller removes the label).
/// Over `max` bytes: drop every desc, then keep the newest tasks (by since) that fit, then, if the crons alone do not
/// fit, the first crons that do. Kept tasks stay in their original order.
pub fn build_bg(tasks: &[Value], crons: &[Value], at: f64, w: f64, max: usize) -> String {
    if tasks.is_empty() && crons.is_empty() {
        return String::new();
    }
    let full = build(at, w, tasks, crons, false);
    if bytes(&full) <= max {
        return to_json(&full);
    }
    let nodesc: Vec<Value> = tasks
        .iter()
        .map(|t| {
            let mut t = t.clone();
            if let Some(o) = t.as_object_mut() {
                o.shift_remove("desc");
            }
            t
        })
        .collect();
    let b = build(at, w, &nodesc, crons, true);
    if bytes(&b) <= max {
        return to_json(&b);
    }
    let since = |i: usize| {
        let n = js_number(nodesc[i].get("since"));
        if n.is_nan() {
            0.0
        } else {
            n
        }
    };
    let mut order: Vec<usize> = (0..nodesc.len()).collect();
    order.sort_by(|&x, &y| since(y).partial_cmp(&since(x)).unwrap_or(std::cmp::Ordering::Equal).then(x.cmp(&y)));
    let keep_newest = |n: usize| -> Vec<Value> {
        let mut keep = vec![false; nodesc.len()];
        for &i in &order[..n] {
            keep[i] = true;
        }
        nodesc.iter().enumerate().filter(|(i, _)| keep[*i]).map(|(_, t)| t.clone()).collect()
    };
    if bytes(&build(at, w, &[], crons, true)) <= max {
        // Largest n that fits (size grows with n): binary search.
        let (mut lo, mut hi) = (0usize, nodesc.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if bytes(&build(at, w, &keep_newest(mid), crons, true)) <= max {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        return to_json(&build(at, w, &keep_newest(lo), crons, true));
    }
    let mut c = crons.len();
    while c > 0 && bytes(&build(at, w, &[], &crons[..c], true)) > max {
        c -= 1;
    }
    to_json(&build(at, w, &[], &crons[..c], true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_empty() {
        assert_eq!(build_bg(&[], &[], 1.0, 1.0, 3500), "");
    }

    #[test]
    fn small_value_is_kept_whole_in_contract_order() {
        let t = vec![json!({"id":"b1","type":"shell","desc":"x","since":5})];
        assert_eq!(
            build_bg(&t, &[], 100.0, 200.0, 3500),
            r#"{"v":1,"at":100,"w":200,"tasks":[{"id":"b1","type":"shell","desc":"x","since":5}],"crons":[]}"#
        );
    }

    #[test]
    fn newest_kept_in_original_order() {
        let t: Vec<Value> = (0..400)
            .map(|i| json!({"id": format!("task-{i}"), "type":"shell", "desc":"x", "since": 1000 + i}))
            .collect();
        let v: Value = serde_json::from_str(&build_bg(&t, &[], 1.0, 1.0, 3500)).unwrap();
        let ids: Vec<i64> =
            v["tasks"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()[5..].parse().unwrap()).collect();
        assert!(!ids.is_empty() && ids.len() < 400);
        assert_eq!(*ids.last().unwrap(), 399);
        assert_eq!(ids[0], 400 - ids.len() as i64);
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
    }
}
