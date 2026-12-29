use crate::probe::MediaFacts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    HandBrake,
    Ffmpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoFlags {
    pub hw_decode: bool,
    pub deinterlace: bool,
}

impl Default for AutoFlags {
    fn default() -> Self {
        AutoFlags { hw_decode: true, deinterlace: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuleDecision {
    pub rule: &'static str,
    pub applied: bool,
    pub args: Vec<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoPlan {
    pub extra_args: Vec<String>,
    pub decisions: Vec<RuleDecision>,
}

impl AutoPlan {
    /// Compact per-file summary written to MasterLog, e.g. `nvdec=on; decomb=off:progressive`.
    pub fn log_summary(&self) -> String {
        self.decisions.iter().map(|d| d.reason.clone()).collect::<Vec<_>>().join("; ")
    }
}

/// Codecs that were verified to decode correctly with HandBrake's NVDEC path (or are in the same family).
pub const NVDEC_CODECS: &[&str] = &["h264", "hevc", "mpeg2video", "mpeg4", "vc1", "wmv3", "vp8", "vp9", "av1"];

/// CLI flags that override the preset's `off` decomb/comb-detect settings.
/// Verified against HandBrakeCLI 1.12.0: `--decomb` (default mode=7) and `--comb-detect` (default preset).
pub const DEINTERLACE_ARGS: &[&str] = &["--decomb", "--comb-detect"];

type RuleFn = fn(&MediaFacts, &AutoFlags) -> RuleDecision;

pub struct AutoRule {
    pub id: &'static str,
    pub applies_to: EngineKind,
    pub eval: RuleFn,
}

pub const RULES: &[AutoRule] = &[
    AutoRule { id: "hw_decode", applies_to: EngineKind::HandBrake, eval: rule_hw_decode },
    AutoRule { id: "deinterlace", applies_to: EngineKind::HandBrake, eval: rule_deinterlace },
];

fn no(rule: &'static str, reason: String) -> RuleDecision {
    RuleDecision { rule, applied: false, args: vec![], reason }
}

fn yes(rule: &'static str, args: &[&str], reason: String) -> RuleDecision {
    RuleDecision { rule, applied: true, args: args.iter().map(|s| s.to_string()).collect(), reason }
}

fn rule_hw_decode(facts: &MediaFacts, flags: &AutoFlags) -> RuleDecision {
    let rule = "hw_decode";
    if !flags.hw_decode {
        return no(rule, "nvdec=disabled:setting".into());
    }
    if !facts.probe_ok {
        return no(rule, "nvdec=off:probe_failed".into());
    }
    if facts.color_space.as_deref().map(|c| c.eq_ignore_ascii_case("gbr")).unwrap_or(false) {
        return no(rule, "nvdec=off:color_space=gbr".into());
    }
    let codec = facts.codec_name.as_deref().unwrap_or("").to_ascii_lowercase();
    if !NVDEC_CODECS.contains(&codec.as_str()) {
        return no(rule, format!("nvdec=off:codec={}", if codec.is_empty() { "unknown" } else { &codec }));
    }
    yes(rule, &["--enable-hw-decoding", "nvdec"], "nvdec=on".into())
}

fn rule_deinterlace(facts: &MediaFacts, flags: &AutoFlags) -> RuleDecision {
    let rule = "deinterlace";
    if !flags.deinterlace {
        return no(rule, "decomb=disabled:setting".into());
    }
    if !facts.probe_ok {
        return no(rule, "decomb=off:probe_failed".into());
    }
    if !facts.is_interlaced {
        return no(rule, "decomb=off:progressive".into());
    }
    yes(rule, DEINTERLACE_ARGS, format!("decomb=on:field_order={}", facts.field_order.as_deref().unwrap_or("interlaced")))
}

/// Evaluate all applicable rules in table order. Args from applied rules are concatenated in order.
pub fn evaluate(facts: &MediaFacts, engine: EngineKind, flags: &AutoFlags) -> AutoPlan {
    let mut plan = AutoPlan::default();
    for rule in RULES {
        if rule.applies_to != engine {
            continue;
        }
        let decision = (rule.eval)(facts, flags);
        if decision.applied {
            plan.extra_args.extend(decision.args.iter().cloned());
        }
        plan.decisions.push(decision);
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h264_progressive() -> MediaFacts {
        MediaFacts {
            probe_ok: true,
            codec_name: Some("h264".into()),
            color_space: Some("bt709".into()),
            field_order: Some("progressive".into()),
            is_interlaced: false,
            bit_depth: 8,
            ..Default::default()
        }
    }

    #[test]
    fn progressive_h264_gets_nvdec_only() {
        let plan = evaluate(&h264_progressive(), EngineKind::HandBrake, &AutoFlags::default());
        assert_eq!(plan.extra_args, vec!["--enable-hw-decoding", "nvdec"]);
        assert_eq!(plan.log_summary(), "nvdec=on; decomb=off:progressive");
    }

    #[test]
    fn gbr_h264_skips_nvdec() {
        let mut f = h264_progressive();
        f.color_space = Some("gbr".into());
        let plan = evaluate(&f, EngineKind::HandBrake, &AutoFlags::default());
        assert!(plan.extra_args.is_empty());
        assert_eq!(plan.decisions[0].reason, "nvdec=off:color_space=gbr");
    }

    #[test]
    fn gbr_case_insensitive() {
        let mut f = h264_progressive();
        f.color_space = Some("GBR".into());
        let plan = evaluate(&f, EngineKind::HandBrake, &AutoFlags::default());
        assert!(plan.extra_args.is_empty());
    }

    #[test]
    fn interlaced_source_gets_decomb() {
        let mut f = h264_progressive();
        f.field_order = Some("tt".into());
        f.is_interlaced = true;
        let plan = evaluate(&f, EngineKind::HandBrake, &AutoFlags::default());
        assert_eq!(plan.extra_args, vec!["--enable-hw-decoding", "nvdec", "--decomb", "--comb-detect"]);
        assert_eq!(plan.log_summary(), "nvdec=on; decomb=on:field_order=tt");
    }

    #[test]
    fn unknown_codec_skips_nvdec() {
        let mut f = h264_progressive();
        f.codec_name = Some("theora".into());
        let plan = evaluate(&f, EngineKind::HandBrake, &AutoFlags::default());
        assert!(plan.extra_args.is_empty());
        assert_eq!(plan.decisions[0].reason, "nvdec=off:codec=theora");
    }

    #[test]
    fn probe_failed_uses_safe_defaults() {
        let f = MediaFacts { probe_ok: false, ..Default::default() };
        let plan = evaluate(&f, EngineKind::HandBrake, &AutoFlags::default());
        assert!(plan.extra_args.is_empty());
        assert_eq!(plan.log_summary(), "nvdec=off:probe_failed; decomb=off:probe_failed");
    }

    #[test]
    fn flags_off_disable_rules() {
        let mut f = h264_progressive();
        f.field_order = Some("tt".into());
        f.is_interlaced = true;
        let flags = AutoFlags { hw_decode: false, deinterlace: false };
        let plan = evaluate(&f, EngineKind::HandBrake, &flags);
        assert!(plan.extra_args.is_empty());
        assert_eq!(plan.log_summary(), "nvdec=disabled:setting; decomb=disabled:setting");
    }

    #[test]
    fn ffmpeg_engine_runs_no_handbrake_rules() {
        let plan = evaluate(&h264_progressive(), EngineKind::Ffmpeg, &AutoFlags::default());
        assert!(plan.extra_args.is_empty());
        assert!(plan.decisions.is_empty());
    }

    #[test]
    fn hevc_10bit_progressive_gets_nvdec() {
        let mut f = h264_progressive();
        f.codec_name = Some("hevc".into());
        f.bit_depth = 10;
        let plan = evaluate(&f, EngineKind::HandBrake, &AutoFlags::default());
        assert_eq!(plan.extra_args, vec!["--enable-hw-decoding", "nvdec"]);
    }
}
