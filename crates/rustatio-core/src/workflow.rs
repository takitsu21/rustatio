use crate::faker::{FakerConfig, FakerStats, PostStopAction};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Graph")]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct Workflow(Graph);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub items: Vec<Workflow>,
    pub default: Option<Workflow>,
    pub disabled: bool,
    pub revision: u64,
}

impl Library {
    pub fn defaults(&self, config: Option<FakerConfig>) -> Option<FakerConfig> {
        if self.default.is_some() || self.disabled {
            Some(self.apply(config.unwrap_or_default()))
        } else {
            config
        }
    }

    pub fn apply(&self, mut config: FakerConfig) -> FakerConfig {
        if self.disabled {
            config.workflow = None;
            config.stop_at_ratio = None;
            config.effective_stop_at_ratio = None;
            config.stop_at_uploaded = None;
            config.stop_at_downloaded = None;
            config.stop_at_seed_time = None;
        } else if let Some(flow) = &self.default {
            config.workflow = Some(std::sync::Arc::new(flow.clone()));
        }
        config
    }

    pub fn replace(&mut self, mut next: Self) -> Result<Self, String> {
        if next.disabled && next.default.is_some() {
            return Err("Choose a workflow or disable automation, not both.".into());
        }
        if next.revision != self.revision {
            return Err("Workflows changed elsewhere. Reload before saving.".into());
        }
        let mut names = std::collections::HashSet::new();
        if next.items.iter().any(|flow| !names.insert(flow.0.name.trim().to_lowercase())) {
            return Err("Choose a unique workflow name.".into());
        }
        next.revision = self.revision.wrapping_add(1);
        Ok(std::mem::replace(self, next))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
struct Graph {
    name: String,
    /// Start with update at index 0. Connect all blocks in a tree using zero-based next (yes) and otherwise (no) indices. Rates are KiB/s, amounts GiB. Supply distinct x,y canvas positions.
    blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
struct Block {
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    next: Option<usize>,
    otherwise: Option<usize>,
    #[serde(flatten)]
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
enum Kind {
    Update,
    Condition(Rule),
    And {
        conditions: Vec<Rule>,
    },
    Or {
        conditions: Vec<Rule>,
    },
    Upload {
        value: f64,
    },
    Download {
        value: f64,
    },
    Stop,
    Delete,
    DeleteFile,
    Idle,
    /// Alternate between seeding and pausing for random durations.
    Cycle(Cycle),
}

/// Phase lengths in hours. Each phase picks a random length between its min and max.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub(crate) struct Cycle {
    seed_min: f64,
    seed_max: f64,
    pause_min: f64,
    pause_max: f64,
}

impl Cycle {
    const MIN_HOURS: f64 = 0.1;
    const MAX_HOURS: f64 = 8760.0;

    fn is_valid(self) -> bool {
        [(self.seed_min, self.seed_max), (self.pause_min, self.pause_max)]
            .iter()
            .all(|&(min, max)| Self::MIN_HOURS <= min && min <= max && max <= Self::MAX_HOURS)
    }

    /// Returns how long the cycle paused between two session times, and whether it is paused at `to`.
    ///
    /// Phase lengths derive from the torrent, so the persisted session time is
    /// enough to resume the same schedule after a restart.
    pub(crate) fn paused_between(
        self,
        from: Duration,
        to: Duration,
        info_hash: &[u8; 20],
    ) -> (Duration, bool) {
        let mut seed =
            info_hash.iter().fold(0_u64, |acc, &byte| acc.rotate_left(8) ^ u64::from(byte));
        let mut start = Duration::ZERO;
        let mut total = Duration::ZERO;
        loop {
            for (min, max, paused) in
                [(self.seed_min, self.seed_max, false), (self.pause_min, self.pause_max, true)]
            {
                let hours = (max - min).mul_add(next_fraction(&mut seed), min);
                let end = start + Duration::from_secs_f64(hours * 3600.0);
                if paused {
                    total += end.min(to).saturating_sub(start.max(from));
                }
                if to < end {
                    return (total, paused);
                }
                start = end;
            }
        }
    }
}

/// `SplitMix64` step scaled to `0..1`. Unlike `rand`, its output never changes between versions.
fn next_fraction(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as f64 / u64::MAX as f64
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
struct Rule {
    metric: Metric,
    op: Operator,
    value: f64,
}

impl Rule {
    /// `None` when the rule needs peer counts the tracker has not sent yet.
    fn matches(self, stats: &FakerStats, config: &FakerConfig) -> Option<bool> {
        let known = match self.metric {
            Metric::Seeders => stats.seeders_known,
            Metric::Leechers => stats.leechers_known,
            _ => true,
        };
        if !known {
            return None;
        }
        let current = self.metric.read(stats);
        let target = self.metric == Metric::Target;
        let value = if target { config.stop_at_ratio.unwrap_or(self.value) } else { self.value };
        Some(match self.op {
            Operator::AtLeast => current >= if target { value - 0.001 } else { value },
            Operator::AtMost => current <= value,
            Operator::Below => current < value,
            Operator::Above => current > value,
        })
    }

    /// Whether any rule gives `wanted`. `None` when it depends on an unknown one.
    fn any_is(
        rules: &[Self],
        wanted: bool,
        stats: &FakerStats,
        config: &FakerConfig,
    ) -> Option<bool> {
        let mut unknown = false;
        for rule in rules {
            match rule.matches(stats, config) {
                Some(matched) if matched == wanted => return Some(true),
                Some(_) => {}
                None => unknown = true,
            }
        }
        (!unknown).then_some(false)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
enum Metric {
    Ratio,
    Uploaded,
    Downloaded,
    /// Hours since the session started.
    Hours,
    /// Hours seeded with the full torrent, across all sessions.
    SeedHours,
    Seeders,
    Leechers,
    Completion,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
enum Operator {
    #[serde(rename = ">=")]
    AtLeast,
    #[serde(rename = "<=")]
    AtMost,
    #[serde(rename = "<")]
    Below,
    #[serde(rename = ">")]
    Above,
}

impl TryFrom<Graph> for Workflow {
    type Error = &'static str;

    fn try_from(graph: Graph) -> Result<Self, Self::Error> {
        if graph.name.trim().is_empty() || !(2..=256).contains(&graph.blocks.len()) {
            return Err("Workflows need a name and 2–256 blocks");
        }
        let mut visited = vec![false; graph.blocks.len()];
        let mut pending = vec![0];
        for (index, block) in graph.blocks.iter().enumerate() {
            if matches!(block.kind, Kind::Update) != (index == 0) {
                return Err("Only the first block may be the update trigger");
            }
            block.validate()?;
        }
        while let Some(index) = pending.pop() {
            let block = graph.blocks.get(index).ok_or("Missing workflow destination")?;
            if visited[index] {
                return Err("A block cannot have multiple inputs or loop back");
            }
            visited[index] = true;
            pending.extend(block.next);
            pending.extend(block.otherwise);
        }
        if visited.contains(&false) {
            return Err("Disconnected workflow block");
        }
        Ok(Self(graph))
    }
}

impl Block {
    fn validate(&self) -> Result<(), &'static str> {
        let condition =
            matches!(self.kind, Kind::Condition(_) | Kind::And { .. } | Kind::Or { .. });
        if !condition && self.otherwise.is_some() {
            return Err("Only conditions have a No output");
        }
        if (condition || matches!(self.kind, Kind::Update))
            && self.next.is_none()
            && self.otherwise.is_none()
        {
            return Err("Connect a destination");
        }
        match self.kind {
            Kind::And { ref conditions } | Kind::Or { ref conditions }
                if !(2..=32).contains(&conditions.len())
                    || conditions
                        .iter()
                        .any(|rule| !rule.value.is_finite() || rule.value < 0.0) =>
            {
                Err("Groups require 2–32 valid conditions")
            }
            Kind::Stop | Kind::Idle | Kind::Delete | Kind::DeleteFile | Kind::Cycle(_)
                if self.next.is_some() =>
            {
                Err("Terminal actions have no output")
            }
            Kind::Cycle(cycle) if !cycle.is_valid() => {
                Err("Cycle phases need 0.1–8760 hours, with min no greater than max")
            }
            Kind::Condition(Rule { value, .. })
            | Kind::Upload { value }
            | Kind::Download { value }
                if !value.is_finite() || value < 0.0 =>
            {
                Err("Invalid workflow value")
            }
            Kind::Upload { value } | Kind::Download { value } if value > 1_000_000.0 => {
                Err("Rate exceeds 1000000 KiB/s")
            }
            _ => Ok(()),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Decision {
    pub action: Option<PostStopAction>,
    pub upload: Option<f64>,
    pub download: Option<f64>,
    pub delete_file: bool,
    pub cycle: Option<Cycle>,
}

impl Metric {
    fn read(self, stats: &FakerStats) -> f64 {
        match self {
            Self::Ratio | Self::Target => stats.ratio,
            Self::Uploaded => stats.uploaded as f64 / 1_073_741_824.0,
            Self::Downloaded => stats.downloaded as f64 / 1_073_741_824.0,
            Self::Hours => stats.elapsed_time.as_secs_f64() / 3600.0,
            Self::SeedHours => stats.total_seed_time.as_secs_f64() / 3600.0,
            Self::Seeders => stats.seeders as f64,
            Self::Leechers => stats.leechers as f64,
            Self::Completion => stats.torrent_completion,
        }
    }
}

impl Workflow {
    pub(crate) fn evaluate(&self, stats: &FakerStats, config: &FakerConfig) -> Decision {
        self.evaluate_from(Some(0), Decision::default(), stats, config)
    }

    fn evaluate_from(
        &self,
        mut cursor: Option<usize>,
        mut result: Decision,
        stats: &FakerStats,
        config: &FakerConfig,
    ) -> Decision {
        while let Some(block) = cursor.and_then(|i| self.0.blocks.get(i)) {
            cursor = block.next;
            let matched = match block.kind {
                Kind::Condition(rule) => rule.matches(stats, config),
                Kind::And { ref conditions } => {
                    Rule::any_is(conditions, false, stats, config).map(|failed| !failed)
                }
                Kind::Or { ref conditions } => Rule::any_is(conditions, true, stats, config),
                _ => Some(true),
            };
            match matched {
                Some(true) => {}
                Some(false) => cursor = block.otherwise,
                None => {
                    // Actions are final, so only act when both answers lead to the same one.
                    let no = self.evaluate_from(block.otherwise, result, stats, config);
                    if no.action.is_none() {
                        return no;
                    }
                    let yes = self.evaluate_from(block.next, result, stats, config);
                    if yes.action.is_none() {
                        return yes;
                    }
                    let same = yes.action == no.action && yes.delete_file == no.delete_file;
                    if same {
                        return no;
                    }
                    // Both answers end the transfers: hold them until the counts tell which.
                    return Decision { upload: Some(0.0), download: Some(0.0), ..result };
                }
            }
            match block.kind {
                Kind::Update | Kind::Condition(_) | Kind::And { .. } | Kind::Or { .. } => {}
                Kind::Stop => result.action = Some(PostStopAction::StopSeeding),
                Kind::Delete => result.action = Some(PostStopAction::DeleteInstance),
                Kind::DeleteFile => {
                    result.delete_file = true;
                    result.action = Some(PostStopAction::DeleteInstance);
                }
                Kind::Idle => result.action = Some(PostStopAction::Idle),
                Kind::Cycle(cycle) => result.cycle = Some(cycle),
                Kind::Upload { value } => result.upload = Some(value),
                Kind::Download { value } => result.download = Some(value),
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::faker::RatioFaker;
    use serde_json::json;

    const GIB: u64 = 1_073_741_824;

    #[test]
    fn grouped_conditions_route_both_outputs() -> Result<(), serde_json::Error> {
        let config = FakerConfig::default();
        let mut stats = RatioFaker::stats_from_config(&config);
        stats.seeders_known = true;
        stats.leechers_known = true;
        for kind in ["and", "or"] {
            let graph = json!({"name":"Group","blocks":[
                {"kind":"update","next":1},
                {"kind":kind,"conditions":[{"metric":"ratio","op":">=","value":2},
                    {"metric":"seeders","op":">","value":10}],"next":2,"otherwise":3},
                {"kind":"stop"},{"kind":"idle"}
            ]});
            let group: Workflow = serde_json::from_value(graph)?;
            for (ratio, seeders, all, any) in [
                (1., 10, false, false),
                (2., 10, false, true),
                (1., 11, false, true),
                (2., 11, true, true),
            ] {
                stats.ratio = ratio;
                stats.seeders = seeders;
                let matched = if kind == "and" { all } else { any };
                let expected =
                    if matched { PostStopAction::StopSeeding } else { PostStopAction::Idle };
                assert_eq!(group.evaluate(&stats, &config).action, Some(expected));
            }
        }
        Ok(())
    }

    #[test]
    fn unknown_peer_counts_do_not_trigger_actions() -> Result<(), serde_json::Error> {
        let low = json!({"metric":"seeders","op":"<","value":5});
        let ratio = json!({"metric":"ratio","op":">=","value":2});
        let stop = Some(PostStopAction::StopSeeding);
        let idle = Some(PostStopAction::Idle);
        let delete = Some(PostStopAction::DeleteInstance);
        // Blocks after the trigger, then the action below and above ratio 2.
        for (blocks, below, above) in [
            (
                json!([{"kind":"condition","metric":"seeders","op":"<","value":5,"next":2},
                {"kind":"stop"}]),
                None,
                None,
            ),
            (
                json!([{"kind":"condition","metric":"seeders","op":">=","value":5,"next":2,"otherwise":3},
                {"kind":"upload","value":9}, {"kind":"stop"}]),
                None,
                None,
            ),
            // A later ratio limit holds transfers, but the action waits for the counts.
            (
                json!([{"kind":"condition","metric":"seeders","op":"<","value":5,"next":2,"otherwise":3},
                {"kind":"idle"}, {"kind":"condition","metric":"ratio","op":">=","value":2,"next":4},
                {"kind":"stop"}]),
                None,
                None,
            ),
            // The known rule settles the group when it can.
            (
                json!([{"kind":"or","conditions":[low, ratio],"next":2}, {"kind":"stop"}]),
                None,
                stop,
            ),
            (
                json!([{"kind":"and","conditions":[low, ratio],"next":2,"otherwise":3},
                {"kind":"upload","value":9}, {"kind":"idle"}]),
                idle,
                None,
            ),
            // The answers lead to different actions: wait for the counts.
            (
                json!([{"kind":"condition","metric":"seeders","op":"<","value":5,"next":2,"otherwise":3},
                {"kind":"idle"}, {"kind":"stop"}]),
                None,
                None,
            ),
            // Only one answer deletes, or deletes the file: wait for the counts.
            (
                json!([{"kind":"condition","metric":"seeders","op":"<","value":5,"next":2,"otherwise":3},
                {"kind":"idle"}, {"kind":"delete_file"}]),
                None,
                None,
            ),
            (
                json!([{"kind":"condition","metric":"seeders","op":"<","value":5,"next":2,"otherwise":3},
                {"kind":"delete"}, {"kind":"delete_file"}]),
                None,
                None,
            ),
            (
                json!([{"kind":"condition","metric":"seeders","op":"<","value":5,"next":2,"otherwise":3},
                {"kind":"delete"}, {"kind":"delete"}]),
                delete,
                delete,
            ),
        ] {
            let mut all = vec![json!({"kind":"update","next":1})];
            all.extend(blocks.as_array().cloned().unwrap_or_default());
            let flow: Workflow = serde_json::from_value(json!({"name":"Unknown","blocks":all}))?;
            let config = FakerConfig::default();
            let mut stats = RatioFaker::stats_from_config(&config);
            for (ratio, want) in [(1.0, below), (2.0, above)] {
                stats.ratio = ratio;
                let decision = flow.evaluate(&stats, &config);
                assert_eq!(decision.action, want, "{blocks} at {ratio}");
                assert!(!decision.delete_file, "{blocks} at {ratio}");
            }
        }
        Ok(())
    }

    #[test]
    fn preset_snapshot_and_disabled_override() -> Result<(), serde_json::Error> {
        let preset: crate::faker::PresetSettings = serde_json::from_value(json!({
            "workflow":flow("ratio",">=",2.)?, "stopAtRatioEnabled":true, "stopAtRatio":3.
        }))?;
        let config: FakerConfig = preset.into();
        assert!(config.workflow.is_some());
        let library: Library = serde_json::from_value(json!({"disabled":true}))?;
        let disabled = library.defaults(Some(config));
        assert!(disabled.is_some_and(|c| c.workflow.is_none() && c.stop_at_ratio.is_none()));
        Ok(())
    }

    fn flow(metric: &str, op: &str, value: f64) -> Result<Workflow, serde_json::Error> {
        serde_json::from_value(json!({
            "name": "Boundary",
            "blocks": [
                {"kind": "update", "next": 1},
                {"kind": "condition", "metric": metric, "op": op, "value": value, "next": 2, "otherwise": 3},
                {"kind": "stop"},
                {"kind": "idle"}
            ]
        }))
    }

    fn point(
        metric: &str,
        offset: i8,
    ) -> Result<(FakerConfig, FakerStats), Box<dyn std::error::Error>> {
        let mut config = FakerConfig::default();
        let mut stats = RatioFaker::stats_from_config(&config);
        stats.seeders_known = true;
        stats.leechers_known = true;
        let step = f64::from(offset);
        match metric {
            "ratio" => stats.ratio = step.mul_add(0.01, 2.0),
            "uploaded" => stats.uploaded = (2 * GIB).wrapping_add_signed(i64::from(offset) * 1024),
            "downloaded" => {
                stats.downloaded = (2 * GIB).wrapping_add_signed(i64::from(offset) * 1024);
            }
            "hours" => stats.elapsed_time = Duration::from_secs_f64(7200.0 + step),
            "seed_hours" => stats.total_seed_time = Duration::from_secs_f64(7200.0 + step),
            "seeders" => stats.seeders = 10 + i64::from(offset),
            "leechers" => stats.leechers = 10 + i64::from(offset),
            "completion" => stats.torrent_completion = 50.0 + step,
            "target" => {
                config.stop_at_ratio = Some(2.0);
                stats.ratio = step.mul_add(0.01, 2.0 - 0.001);
            }
            other => return Err(format!("unknown metric: {other}").into()),
        }
        Ok((config, stats))
    }

    #[test]
    fn library_defaults_are_snapshots() -> Result<(), Box<dyn std::error::Error>> {
        let mut library = super::Library::default();
        let next = serde_json::from_str(
            r#"{"default":{"name":"Stop","blocks":[{"kind":"update","next":1},{"kind":"stop"}]}}"#,
        )?;
        let old = library.replace(next)?;
        let config = library.apply(FakerConfig::default());
        assert!(library.replace(old).is_err());
        library.replace(super::Library { revision: 1, ..super::Library::default() })?;
        assert!(config.workflow.is_some());
        assert!(library.apply(FakerConfig::default()).workflow.is_none());
        Ok(())
    }

    #[test]
    fn branches_at_exact_threshold() -> Result<(), serde_json::Error> {
        let flow: Workflow = serde_json::from_value(json!({
            "name":"Ratio",
            "blocks":[
                {"kind":"update","next":1},
                {"kind":"condition","metric":"ratio","op":">=","value":1.15,"next":2,"otherwise":3},
                {"kind":"stop"},
                {"kind":"upload","value":500}
            ]
        }))?;
        let config = FakerConfig::default();
        let mut stats = crate::faker::RatioFaker::stats_from_config(&config);
        stats.ratio = 1.149;
        assert_eq!(flow.evaluate(&stats, &config).upload, Some(500.0));
        stats.ratio = 1.15;
        assert_eq!(flow.evaluate(&stats, &config).action, Some(PostStopAction::StopSeeding));
        Ok(())
    }

    #[test]
    fn all_conditions_and_operators_obey_boundaries() -> Result<(), Box<dyn std::error::Error>> {
        let cases = [
            ("ratio", 2.0),
            ("uploaded", 2.0),
            ("downloaded", 2.0),
            ("hours", 2.0),
            ("seed_hours", 2.0),
            ("seeders", 10.0),
            ("leechers", 10.0),
            ("completion", 50.0),
        ];
        let operators = [
            (">=", [false, true, true]),
            ("<=", [true, true, false]),
            (">", [false, false, true]),
            ("<", [true, false, false]),
        ];
        for (metric, value) in cases {
            for (op, expected) in operators {
                let flow = flow(metric, op, value)?;
                for (offset, want) in [-1, 0, 1].into_iter().zip(expected) {
                    let (config, stats) = point(metric, offset)?;
                    let action = flow.evaluate(&stats, &config).action;
                    let want =
                        if want { PostStopAction::StopSeeding } else { PostStopAction::Idle };
                    assert_eq!(action, Some(want), "{metric} {op} at offset {offset}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn target_operators_only_tolerate_at_least_boundary() -> Result<(), serde_json::Error> {
        let config = FakerConfig { stop_at_ratio: Some(2.0), ..FakerConfig::default() };
        for (op, ratio, stops) in [
            (">=", 1.9985, false),
            (">=", 1.999, true),
            ("<=", 2.0, true),
            ("<=", 2.001, false),
            ("<", 1.999, true),
            ("<", 2.0, false),
            (">", 1.999, false),
            (">", 2.001, true),
        ] {
            let flow = flow("target", op, 99.0)?;
            let mut stats = RatioFaker::stats_from_config(&config);
            stats.ratio = ratio;
            let want = if stops { PostStopAction::StopSeeding } else { PostStopAction::Idle };
            assert_eq!(flow.evaluate(&stats, &config).action, Some(want), "target {op} {ratio}");
        }
        Ok(())
    }

    #[test]
    fn target_without_instance_goal_uses_condition_value() -> Result<(), serde_json::Error> {
        let flow = flow("target", ">=", 2.0)?;
        let config = FakerConfig::default();
        let mut stats = RatioFaker::stats_from_config(&config);
        for (ratio, want) in [
            (1.997, Some(PostStopAction::Idle)),
            (1.999, Some(PostStopAction::StopSeeding)),
            (2.1, Some(PostStopAction::StopSeeding)),
        ] {
            stats.ratio = ratio;
            assert_eq!(flow.evaluate(&stats, &config).action, want, "ratio {ratio}");
        }
        Ok(())
    }

    #[test]
    fn chains_rates_conditions_and_all_actions() -> Result<(), serde_json::Error> {
        let flow: Workflow = serde_json::from_value(json!({
            "name": "Chain",
            "blocks": [
                {"kind": "update", "next": 1},
                {"kind": "upload", "value": 250, "next": 2},
                {"kind": "download", "value": 125, "next": 3},
                {"kind": "condition", "metric": "ratio", "op": ">=", "value": 2, "next": 4, "otherwise": 5},
                {"kind": "stop"},
                {"kind": "condition", "metric": "hours", "op": ">=", "value": 1, "next": 6, "otherwise": 7},
                {"kind": "delete"},
                {"kind": "idle"}
            ]
        }))?;
        let config = FakerConfig::default();
        let mut stats = RatioFaker::stats_from_config(&config);
        for (ratio, secs, want) in [
            (2.0, 60, PostStopAction::StopSeeding),
            (1.0, 7200, PostStopAction::DeleteInstance),
            (1.0, 1800, PostStopAction::Idle),
        ] {
            stats.ratio = ratio;
            stats.elapsed_time = Duration::from_secs(secs);
            let decision = flow.evaluate(&stats, &config);
            assert_eq!(decision.upload, Some(250.0));
            assert_eq!(decision.download, Some(125.0));
            assert_eq!(decision.action, Some(want));
        }
        Ok(())
    }

    #[test]
    fn condition_branches_can_end_without_an_action() -> Result<(), serde_json::Error> {
        let only_yes: Workflow = serde_json::from_value(json!({
            "name": "Only yes",
            "blocks": [
                {"kind": "update", "next": 1},
                {"kind": "condition", "metric": "ratio", "op": ">=", "value": 5, "next": 2},
                {"kind": "stop"}
            ]
        }))?;
        let only_no: Workflow = serde_json::from_value(json!({
            "name": "Only no",
            "blocks": [
                {"kind": "update", "next": 1},
                {"kind": "condition", "metric": "ratio", "op": ">=", "value": 5, "otherwise": 2},
                {"kind": "delete"}
            ]
        }))?;
        let config = FakerConfig::default();
        let mut stats = RatioFaker::stats_from_config(&config);
        stats.ratio = 1.0;
        assert_eq!(only_yes.evaluate(&stats, &config).action, None);
        assert_eq!(only_no.evaluate(&stats, &config).action, Some(PostStopAction::DeleteInstance));
        stats.ratio = 5.0;
        assert_eq!(only_yes.evaluate(&stats, &config).action, Some(PostStopAction::StopSeeding));
        assert_eq!(only_no.evaluate(&stats, &config).action, None);
        Ok(())
    }

    #[test]
    fn persisted_workflow_uses_the_instance_target() -> Result<(), serde_json::Error> {
        let mut config = FakerConfig { stop_at_ratio: Some(1.7), ..FakerConfig::default() };
        config.workflow = serde_json::from_value(json!({
            "name":"My stop rules", "blocks":[
                {"kind":"update","next":1},
                {"kind":"condition","metric":"target","op":">=","value":2,"next":2},
                {"kind":"idle"}
            ]
        }))?;
        let restored: FakerConfig = serde_json::from_str(&serde_json::to_string(&config)?)?;
        assert_eq!(restored.workflow, config.workflow);
        let mut stats = crate::faker::RatioFaker::stats_from_config(&restored);
        stats.ratio = 1.6995;
        let action =
            restored.workflow.as_ref().and_then(|flow| flow.evaluate(&stats, &restored).action);
        assert_eq!(action, Some(PostStopAction::Idle));
        Ok(())
    }

    #[test]
    fn delete_file_always_removes_the_instance() -> Result<(), serde_json::Error> {
        let config = FakerConfig::default();
        let stats = RatioFaker::stats_from_config(&config);
        let flow: Workflow = serde_json::from_value(json!({
            "name": "Remove file",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
        }))?;
        let decision = flow.evaluate(&stats, &config);
        assert!(decision.delete_file);
        assert_eq!(decision.action, Some(PostStopAction::DeleteInstance));
        Ok(())
    }

    #[test]
    fn cycle_alternates_within_bounds_and_varies() -> Result<(), serde_json::Error> {
        let cycle: Cycle = serde_json::from_value(
            json!({"seed_min": 3, "seed_max": 6, "pause_min": 1, "pause_max": 3}),
        )?;
        let hash = [7; 20];
        let is_paused = |elapsed, hash| cycle.paused_between(elapsed, elapsed, hash).1;
        let mut phases = Vec::new();
        let mut paused = false;
        let mut minutes = 0;
        for minute in 0..60 * 24 * 60_u64 {
            let next = is_paused(Duration::from_secs(minute * 60), &hash);
            if next != paused {
                phases.push((paused, minute - minutes));
                (paused, minutes) = (next, minute);
            }
        }
        assert!(phases.len() > 100);
        for (index, &(paused, length)) in phases.iter().enumerate() {
            assert_eq!(paused, index % 2 == 1, "a session starts by seeding, then alternates");
            let (min, max) = if paused { (60, 180) } else { (180, 360) };
            assert!((min - 1..=max + 1).contains(&length), "{paused} lasted {length} min");
        }
        assert!(phases.iter().any(|&(paused, length)| !paused && length < 240));
        assert!(phases.iter().any(|&(paused, length)| !paused && length > 300));
        let differs = (0..60 * 24_u64).any(|minute| {
            let elapsed = Duration::from_secs(minute * 60);
            is_paused(elapsed, &hash) != is_paused(elapsed, &[8; 20])
        });
        assert!(differs, "torrents should not switch together");
        Ok(())
    }

    #[test]
    fn accepts_256_blocks_and_rejects_more() {
        let mut blocks = vec![json!({"kind": "update", "next": 1})];
        for index in 1..255 {
            blocks.push(json!({"kind": "upload", "value": 1, "next": index + 1}));
        }
        blocks.push(json!({"kind": "stop"}));
        let parsed =
            serde_json::from_value::<Workflow>(json!({"name": "Max", "blocks": blocks.clone()}));
        assert!(parsed.is_ok());
        blocks.push(json!({"kind": "stop"}));
        let extra =
            serde_json::from_value::<Workflow>(json!({"name": "Too many", "blocks": blocks}));
        assert!(matches!(extra, Err(error) if error.is_data()));
    }

    #[test]
    fn rejects_invalid_workflows() {
        let cases = [
            ("cycle", json!([{"kind":"update","next":1},{"kind":"upload","value":1,"next":1}])),
            ("missing destination", json!([{"kind":"update","next":2},{"kind":"stop"}])),
            (
                "disconnected block",
                json!([{"kind":"update","next":1},{"kind":"idle"},{"kind":"stop"}]),
            ),
            ("negative rate", json!([{"kind":"update","next":1},{"kind":"upload","value":-1}])),
            ("missing output", json!([{"kind":"update","next":1}])),
            ("update not first", json!([{"kind":"stop"},{"kind":"update","next":1}])),
            (
                "empty group",
                json!([{"kind":"update","next":1},{"kind":"or","conditions":[],"next":2},{"kind":"stop"}]),
            ),
            (
                "condition without output",
                json!([{"kind":"update","next":1},{"kind":"condition","metric":"ratio","op":">=","value":1}]),
            ),
            (
                "duplicate input",
                json!([{"kind":"update","next":1},{"kind":"condition","metric":"ratio","op":">=","value":1,"next":2,"otherwise":2},{"kind":"stop"}]),
            ),
            (
                "terminal output",
                json!([{"kind":"update","next":1},{"kind":"condition","metric":"ratio","op":">=","value":1,"next":2},{"kind":"stop","next":3},{"kind":"idle"}]),
            ),
            (
                "non-condition otherwise",
                json!([{"kind":"update","next":1},{"kind":"condition","metric":"ratio","op":">=","value":1,"next":2},{"kind":"upload","value":1,"otherwise":1}]),
            ),
            (
                "delete_file output",
                json!([{"kind":"update","next":1},{"kind":"delete_file","next":2},{"kind":"stop"}]),
            ),
            (
                "rate too high",
                json!([{"kind":"update","next":1},{"kind":"upload","value":1_000_000.1}]),
            ),
            (
                "cycle output",
                json!([{"kind":"update","next":1},{"kind":"cycle","seed_min":1,"seed_max":2,"pause_min":1,"pause_max":2,"next":2},{"kind":"stop"}]),
            ),
            (
                "cycle min above max",
                json!([{"kind":"update","next":1},{"kind":"cycle","seed_min":3,"seed_max":2,"pause_min":1,"pause_max":2}]),
            ),
            (
                "cycle too short",
                json!([{"kind":"update","next":1},{"kind":"cycle","seed_min":0,"seed_max":0,"pause_min":0,"pause_max":0}]),
            ),
            (
                "unknown metric",
                json!([{"kind":"update","next":1},{"kind":"condition","metric":"unknown","op":">=","value":1,"next":2},{"kind":"stop"}]),
            ),
        ];
        for (name, blocks) in cases {
            let result =
                serde_json::from_value::<Workflow>(json!({"name":"Invalid","blocks":blocks}));
            assert!(
                matches!(result, Err(error) if error.is_data()),
                "expected invalid workflow: {name}"
            );
        }
        for name in ["", "   "] {
            let result = serde_json::from_value::<Workflow>(json!({
                "name": name,
                "blocks": [{"kind":"update","next":1},{"kind":"stop"}]
            }));
            assert!(matches!(result, Err(error) if error.is_data()), "blank name");
        }
    }
}
