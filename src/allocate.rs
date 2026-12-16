//! Spend a byte budget where it buys the most perceived quality.
//!
//! Every item (a texture, a lightmap group) has options, each with a size in
//! bytes and a perceptual cost: how much worse it looks than the PC original.
//! Choosing one option per item to fit a budget at the lowest total cost is a
//! multiple-choice knapsack. The greedy here works on each item's lower convex
//! hull: it starts every item at its smallest option and keeps buying the
//! upgrade with the most cost saved per byte that still fits. On the hull that
//! is the Lagrangian optimum, so the result is optimal except for at most one
//! upgrade that did not fit.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub label: String,
    pub bytes: u64,
    pub cost: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub options: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Allocation {
    pub choice: HashMap<String, Choice>,
    pub bytes: u64,
    pub cost: f64,
    pub budget: u64,
}

impl Allocation {
    #[must_use]
    pub fn fits(&self) -> bool {
        self.bytes <= self.budget
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllocateError {
    NoOptions(String),
    DuplicateId(String),
}

impl std::fmt::Display for AllocateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AllocateError::NoOptions(id) => write!(f, "item {id:?} has no options"),
            AllocateError::DuplicateId(id) => write!(f, "item id {id:?} is used twice"),
        }
    }
}

impl std::error::Error for AllocateError {}

/// The options worth buying, smallest first, with falling cost and shrinking returns.
///
/// An option is dropped if a smaller one is as good, or if it lies on or above
/// the line between its neighbours, so no budget would ever choose it.
#[must_use]
pub fn hull(options: &[Choice]) -> Vec<Choice> {
    let mut ordered: Vec<&Choice> = options.iter().collect();
    ordered.sort_by(|a, b| a.bytes.cmp(&b.bytes).then(a.cost.total_cmp(&b.cost)));
    let mut frontier: Vec<&Choice> = Vec::new();
    for o in ordered {
        if frontier.last().is_some_and(|last| o.cost >= last.cost) {
            continue; // bigger and no better
        }
        frontier.push(o);
    }
    let mut result: Vec<&Choice> = Vec::new();
    for o in frontier {
        while let [.., a, b] = result[..] {
            // Drop b while it is not strictly below the chord from a to o.
            let lhs = (b.cost - a.cost) * (o.bytes - a.bytes) as f64;
            let rhs = (o.cost - a.cost) * (b.bytes - a.bytes) as f64;
            if lhs >= rhs {
                result.pop();
            } else {
                break;
            }
        }
        result.push(o);
    }
    result.into_iter().cloned().collect()
}

/// One possible upgrade: move `item` one step up its hull.
struct Upgrade {
    rate: f64,
    extra: u64,
    item: usize,
}

impl PartialEq for Upgrade {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Upgrade {}

impl PartialOrd for Upgrade {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Upgrade {
    /// Most cost saved per byte first; ties go to the smaller upgrade, then the earlier item,
    /// so the result does not depend on heap internals.
    fn cmp(&self, other: &Self) -> Ordering {
        self.rate
            .total_cmp(&other.rate)
            .then(other.extra.cmp(&self.extra))
            .then(other.item.cmp(&self.item))
    }
}

/// Pick one option per item, within budget if any choice can be.
///
/// # Errors
/// When an item has no options or two items share an id.
pub fn allocate(items: &[Item], budget: u64) -> Result<Allocation, AllocateError> {
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(item.id.as_str()) {
            return Err(AllocateError::DuplicateId(item.id.clone()));
        }
        if item.options.is_empty() {
            return Err(AllocateError::NoOptions(item.id.clone()));
        }
    }
    let hulls: Vec<Vec<Choice>> = items.iter().map(|i| hull(&i.options)).collect();
    let mut step = vec![0usize; items.len()];
    let mut total: u64 = hulls.iter().map(|h| h[0].bytes).sum();

    let next = |item: usize, k: usize| -> Option<Upgrade> {
        let h = &hulls[item];
        let (now, up) = (h.get(k)?, h.get(k + 1)?);
        let extra = up.bytes - now.bytes; // never zero on a hull
        Some(Upgrade { rate: (now.cost - up.cost) / extra as f64, extra, item })
    };
    let mut heap: BinaryHeap<Upgrade> = (0..items.len()).filter_map(|i| next(i, 0)).collect();
    while let Some(u) = heap.pop() {
        if total + u.extra > budget {
            // This item cannot climb further; cheaper upgrades elsewhere may still fit.
            continue;
        }
        total += u.extra;
        step[u.item] += 1;
        if let Some(n) = next(u.item, step[u.item]) {
            heap.push(n);
        }
    }

    let choice: HashMap<String, Choice> = items
        .iter()
        .zip(&hulls)
        .zip(&step)
        .map(|((item, h), &k)| (item.id.clone(), h[k].clone()))
        .collect();
    let cost = choice.values().map(|c| c.cost).sum();
    Ok(Allocation { choice, bytes: total, cost, budget })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(pairs: &[(u64, f64)]) -> Vec<Choice> {
        pairs
            .iter()
            .map(|&(bytes, cost)| Choice { label: bytes.to_string(), bytes, cost })
            .collect()
    }

    fn item(id: &str, pairs: &[(u64, f64)]) -> Item {
        Item { id: id.into(), options: opts(pairs) }
    }

    fn brute_force(items: &[Item], budget: u64) -> Option<f64> {
        fn go(items: &[Item], budget: u64, bytes: u64, cost: f64, best: &mut Option<f64>) {
            let Some((first, rest)) = items.split_first() else {
                if bytes <= budget && best.is_none_or(|b| cost < b) {
                    *best = Some(cost);
                }
                return;
            };
            for o in &first.options {
                go(rest, budget, bytes + o.bytes, cost + o.cost, best);
            }
        }
        let mut best = None;
        go(items, budget, 0, 0.0, &mut best);
        best
    }

    type HullCase<'a> = (&'a [(u64, f64)], &'a [u64]);

    #[test]
    fn hull_keeps_only_options_worth_buying() {
        let cases: &[HullCase] = &[
            (&[(10, 5.0)], &[10]),
            // 20 is no better than 10, so it is never worth its bytes.
            (&[(10, 5.0), (20, 5.0), (30, 1.0)], &[10, 30]),
            // 20 sits above the chord from 10 to 30.
            (&[(10, 6.0), (20, 5.0), (30, 0.0)], &[10, 30]),
            // Shrinking returns: all three stay.
            (&[(10, 6.0), (20, 1.0), (30, 0.0)], &[10, 20, 30]),
            // Same size, two costs: the better one wins.
            (&[(10, 6.0), (10, 2.0)], &[10]),
            // Order of input does not matter.
            (&[(30, 0.0), (10, 6.0), (20, 1.0)], &[10, 20, 30]),
        ];
        for (input, want) in cases {
            let got: Vec<u64> = hull(&opts(input)).iter().map(|o| o.bytes).collect();
            assert_eq!(&got, want, "{input:?}");
        }
    }

    #[test]
    fn spends_bytes_where_they_save_most() {
        let items = [
            item("cheap-win", &[(10, 10.0), (20, 0.0)]), // 1.0 saved per byte
            item("poor-win", &[(10, 10.0), (20, 9.0)]),  // 0.1 saved per byte
        ];
        let a = allocate(&items, 30).unwrap();
        assert_eq!(a.choice["cheap-win"].bytes, 20);
        assert_eq!(a.choice["poor-win"].bytes, 10);
        assert_eq!(a.bytes, 30);
        assert!((a.cost - 10.0).abs() < 1e-9);
    }

    #[test]
    fn keeps_buying_smaller_upgrades_after_a_big_one_does_not_fit() {
        let items =
            [item("big", &[(10, 10.0), (100, 0.0)]), item("small", &[(10, 5.0), (15, 4.0)])];
        let a = allocate(&items, 40).unwrap();
        assert_eq!(a.choice["big"].bytes, 10);
        assert_eq!(a.choice["small"].bytes, 15);
    }

    #[test]
    fn reports_when_even_the_smallest_options_do_not_fit() {
        let a = allocate(&[item("a", &[(50, 1.0)]), item("b", &[(60, 1.0)])], 100).unwrap();
        assert!(!a.fits());
        assert_eq!(a.bytes, 110);
    }

    #[test]
    fn bad_items() {
        let dup = [item("a", &[(1, 1.0)]), item("a", &[(1, 1.0)])];
        assert_eq!(allocate(&dup, 10), Err(AllocateError::DuplicateId("a".into())));
        let empty = [Item { id: "a".into(), options: vec![] }];
        assert_eq!(allocate(&empty, 10), Err(AllocateError::NoOptions("a".into())));
    }

    /// A small deterministic generator, so the property test needs no dependency.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    #[test]
    fn close_to_optimal_on_random_instances() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..500 {
            let items: Vec<Item> = (0..=rng.below(4))
                .map(|n| {
                    let k = 1 + rng.below(4) as usize;
                    let mut sizes: Vec<u64> = (0..k).map(|_| 1 + rng.below(59)).collect();
                    sizes.sort_unstable();
                    sizes.dedup();
                    let mut costs: Vec<f64> =
                        sizes.iter().map(|_| rng.below(10_000) as f64 / 1000.0).collect();
                    costs.sort_by(|a, b| b.total_cmp(a));
                    let pairs: Vec<(u64, f64)> = sizes.into_iter().zip(costs).collect();
                    item(&format!("i{n}"), &pairs)
                })
                .collect();
            let budget = 1 + rng.below(150);
            let got = allocate(&items, budget).unwrap();
            match brute_force(&items, budget) {
                None => assert!(!got.fits()),
                Some(best) => {
                    assert!(got.fits());
                    // Optimal up to one upgrade that did not fit: never worse than
                    // the largest single-item cost range.
                    let slack = items
                        .iter()
                        .map(|i| {
                            let hi = i.options.iter().map(|o| o.cost).fold(f64::MIN, f64::max);
                            let lo = i.options.iter().map(|o| o.cost).fold(f64::MAX, f64::min);
                            hi - lo
                        })
                        .fold(0.0, f64::max);
                    assert!(got.cost <= best + slack + 1e-9, "{items:?} budget {budget}");
                }
            }
        }
    }
}
