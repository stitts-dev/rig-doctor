//! Which raid to play next. Each map is scored by how far one raid on it would move the active
//! quests: what a quest leads to counts for more than its own experience, one raid's worth of a long
//! kill count counts for little, and a quest that can be finished there counts extra. The best map
//! comes first, then the best for what would be left. A goal the logs show is done isn't among the
//! tasks. They show that only for marked places, and never the player's level or keys.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Kill,
    /// Surviving a raid.
    Extract,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub text: String,
    pub count: u64,
    pub kind: Kind,
    /// Empty means any map.
    pub maps: Vec<String>,
    /// Keys for it, and things to leave there.
    pub bring: Vec<String>,
}

/// An active quest, with what it takes in a raid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quest {
    pub name: String,
    pub xp: u64,
    /// Every quest further down the line from this one.
    pub leads_to: usize,
    /// Whether it also wants things handed over, which one raid may not turn up.
    pub hands_over: bool,
    pub tasks: Vec<Task>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Todo {
    pub quest: String,
    pub text: String,
    pub count: u64,
}

/// One raid of the plan.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Step {
    pub map: String,
    pub quests: usize,
    /// Those that could be done with after it.
    pub finishes: usize,
    pub leads_to: usize,
    /// The most useful first.
    pub todo: Vec<Todo>,
    pub bring: Vec<String>,
}

/// How many raids ahead the plan looks.
const STEPS: usize = 3;
/// Kills to count on in a raid.
const KILLS: f64 = 5.0;

/// How much of a task one raid is good for.
fn share(t: &Task) -> f64 {
    match t.kind {
        Kind::Kill => (KILLS / t.count.max(1) as f64).min(1.0),
        Kind::Extract => 1.0 / t.count.max(1) as f64,
        Kind::Other => 1.0,
    }
}

fn worth(q: &Quest) -> f64 {
    1.0 + (1.0 + q.leads_to as f64).ln() + (q.xp as f64 / 10_000.0).min(1.0)
}

fn on(t: &Task, map: &str) -> bool {
    t.maps.is_empty() || t.maps.iter().any(|m| m == map)
}

/// Whether one raid on the map could be the last a quest needs.
fn finishes(q: &Quest, map: &str) -> bool {
    !q.hands_over && q.tasks.iter().all(|t| on(t, map) && share(t) >= 1.0)
}

/// How far one raid on the map moves a quest. Nothing when none of its tasks name the map.
fn gain(q: &Quest, map: &str) -> f64 {
    if !q.tasks.iter().any(|t| !t.maps.is_empty() && on(t, map)) {
        return 0.0;
    }
    q.tasks.iter().map(|t| value(q, t, map)).sum()
}

/// A task's part in that.
fn value(q: &Quest, t: &Task, map: &str) -> f64 {
    if !on(t, map) {
        return 0.0;
    }
    worth(q) * share(t) / q.tasks.len() as f64 * if finishes(q, map) { 1.5 } else { 1.0 }
}

/// What one raid on the map does for each task, quest by quest, in order.
pub fn values(quests: &[Quest], map: &str) -> Vec<f64> {
    quests.iter().flat_map(|q| q.tasks.iter().map(move |t| value(q, t, map))).collect()
}

pub fn plan(quests: &[Quest]) -> Vec<Step> {
    let mut left = quests.to_vec();
    let mut out = Vec::new();
    while out.len() < STEPS {
        let mut maps: Vec<&String> = left.iter().flat_map(|q| &q.tasks).flat_map(|t| &t.maps).collect();
        maps.sort();
        maps.dedup();
        let score = |map: &str| left.iter().map(|q| gain(q, map)).sum::<f64>();
        // The first by name when two are even, so the advice doesn't go back and forth.
        let Some(map) = maps.into_iter().rev().max_by(|a, b| score(a).total_cmp(&score(b))).cloned() else { break };
        let mut here: Vec<&Quest> = left.iter().filter(|q| gain(q, &map) > 0.0).collect();
        here.sort_by(|a, b| gain(b, &map).total_cmp(&gain(a, &map)));
        let mut bring: Vec<String> = Vec::new();
        let mut todo = Vec::new();
        for (q, t) in here.iter().flat_map(|q| q.tasks.iter().filter(|t| on(t, &map)).map(move |t| (q, t))) {
            todo.push(Todo { quest: q.name.clone(), text: t.text.clone(), count: t.count });
            for b in &t.bring {
                if !bring.contains(b) {
                    bring.push(b.clone());
                }
            }
        }
        out.push(Step { quests: here.len(), finishes: here.iter().filter(|q| finishes(q, &map)).count(), leads_to: here.iter().map(|q| q.leads_to).sum(), todo, bring, map: map.clone() });
        for q in &mut left {
            if gain(q, &map) > 0.0 {
                q.tasks.retain(|t| !on(t, &map));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(kind: Kind, count: u64, maps: &[&str]) -> Task {
        Task { text: "t".into(), count, kind, maps: maps.iter().map(|m| m.to_string()).collect(), bring: vec![] }
    }
    fn quest(name: &str, leads_to: usize, tasks: Vec<Task>) -> Quest {
        Quest { name: name.into(), xp: 3000, leads_to, hands_over: false, tasks }
    }
    fn maps(all: &[Quest]) -> Vec<String> {
        plan(all).into_iter().map(|s| s.map).collect()
    }

    #[test]
    fn the_map_that_moves_the_most_comes_first_then_what_is_left() {
        let all = [
            quest("a", 0, vec![task(Kind::Other, 1, &["Customs"])]),
            quest("b", 0, vec![task(Kind::Other, 1, &["Woods"])]),
            quest("c", 0, vec![task(Kind::Other, 1, &["Woods", "Customs"])]),
            quest("d", 0, vec![task(Kind::Other, 1, &["Woods"])]),
        ];
        assert_eq!(maps(&all), ["Woods", "Customs"]);
        let first = &plan(&all)[0];
        assert_eq!((first.quests, first.finishes, first.todo.len()), (3, 3, 3));
    }

    #[test]
    fn a_quest_with_much_behind_it_beats_two_dead_ends() {
        let dead = |n| quest(n, 0, vec![task(Kind::Other, 1, &["Woods"])]);
        assert_eq!(maps(&[dead("a"), dead("b"), quest("c", 40, vec![task(Kind::Other, 1, &["Customs"])])])[0], "Customs");
    }

    #[test]
    fn a_long_kill_count_is_not_one_raids_work() {
        let all = [quest("kill", 0, vec![task(Kind::Kill, 50, &["Woods"])]), quest("look", 0, vec![task(Kind::Other, 1, &["Customs"])])];
        assert_eq!(maps(&all), ["Customs", "Woods"]);
        assert_eq!(plan(&all)[1].finishes, 0);
    }

    #[test]
    fn goals_for_any_map_come_along_but_choose_none() {
        let any = quest("any", 90, vec![task(Kind::Kill, 5, &[])]);
        assert!(plan(std::slice::from_ref(&any)).is_empty());
        assert_eq!(maps(&[any, quest("b", 0, vec![task(Kind::Other, 1, &["Woods"])])]), ["Woods"]);
        let both = quest("both", 0, vec![task(Kind::Other, 1, &["Woods"]), task(Kind::Kill, 2, &[])]);
        assert_eq!(plan(&[both])[0].todo.len(), 2);
    }

    #[test]
    fn each_task_has_its_own_worth_on_a_map() {
        let all = [
            quest("both", 0, vec![task(Kind::Kill, 50, &["Woods"]), task(Kind::Other, 1, &["Woods"])]),
            quest("last", 0, vec![task(Kind::Other, 1, &["Woods"])]),
            quest("away", 0, vec![task(Kind::Other, 1, &["Customs"])]),
        ];
        let v = values(&all, "Woods");
        assert!(v[2] > v[1] && v[1] > v[0] && v[0] > 0.0, "{v:?}");
        assert_eq!(v[3], 0.0);
    }

    #[test]
    fn what_to_bring_is_named_once_and_even_maps_keep_their_order() {
        let key = |m: &str| Task { bring: vec!["Key".into()], ..task(Kind::Other, 1, &[m]) };
        let all = [quest("a", 0, vec![key("Woods"), key("Woods")]), quest("b", 0, vec![key("Customs"), key("Customs")])];
        assert_eq!(maps(&all), ["Customs", "Woods"]);
        assert_eq!(plan(&all)[0].bring, ["Key"]);
        assert!(plan(&[]).is_empty());
    }
}
