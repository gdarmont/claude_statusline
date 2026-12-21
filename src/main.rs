mod account;
mod lenient;
mod notify;
mod render;
mod update;

use render::{
    BLUE, CYAN, GRAY, GREEN, INDIGO, OLIVE, ORANGE, PURPLE, RED, SLATE, Section, TEAL, WHITE,
    YELLOW, fmt_duration_ms, fmt_duration_secs, fmt_tokens, format_row, unix_now, usage_colors,
};
use serde::Deserialize;
use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;
use std::process::Command;

#[derive(Deserialize)]
struct Input {
    #[serde(default, deserialize_with = "lenient::option")]
    session_id: Option<String>,
    #[serde(default, deserialize_with = "lenient::option")]
    session_name: Option<String>,
    workspace: Workspace,
    model: Model,
    #[serde(default, deserialize_with = "lenient::option")]
    cost: Option<Cost>,
    #[serde(default, deserialize_with = "lenient::option")]
    context_window: Option<ContextWindow>,
    #[serde(default, deserialize_with = "lenient::option")]
    exceeds_200k_tokens: Option<bool>,
    #[serde(default, deserialize_with = "lenient::option")]
    fast_mode: Option<bool>,
    #[serde(default, deserialize_with = "lenient::option")]
    effort: Option<Effort>,
    #[serde(default, deserialize_with = "lenient::option")]
    thinking: Option<Thinking>,
    #[serde(default, deserialize_with = "lenient::option")]
    rate_limits: Option<RateLimits>,
    #[serde(default, deserialize_with = "lenient::option")]
    prompt_cache: Option<PromptCache>,
    #[serde(default, deserialize_with = "lenient::option")]
    agent: Option<Agent>,
    #[serde(default, deserialize_with = "lenient::option")]
    pr: Option<Pr>,
    #[serde(default, deserialize_with = "lenient::option")]
    worktree: Option<Worktree>,
}

#[derive(Deserialize)]
struct Workspace {
    current_dir: String,
    /// Present when the current directory sits inside a linked git worktree.
    #[serde(default, deserialize_with = "lenient::option")]
    git_worktree: Option<String>,
    /// Present inside a git repository with an `origin` remote.
    #[serde(default, deserialize_with = "lenient::option")]
    repo: Option<Repo>,
}

#[derive(Deserialize)]
struct Repo {
    #[serde(default, deserialize_with = "lenient::option")]
    host: Option<String>,
    #[serde(default, deserialize_with = "lenient::option")]
    owner: Option<String>,
    #[serde(default, deserialize_with = "lenient::option")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct Model {
    display_name: String,
}

// Field names mirror the wire format, prefixes included.
#[allow(clippy::struct_field_names)]
#[derive(Deserialize)]
struct Cost {
    #[serde(default, deserialize_with = "lenient::option")]
    total_cost_usd: Option<f64>,
    #[serde(default, deserialize_with = "lenient::option")]
    total_duration_ms: Option<u64>,
    #[serde(default, deserialize_with = "lenient::option")]
    total_lines_added: Option<u64>,
    #[serde(default, deserialize_with = "lenient::option")]
    total_lines_removed: Option<u64>,
}

#[allow(clippy::struct_field_names)]
#[derive(Deserialize)]
struct ContextWindow {
    #[serde(default, deserialize_with = "lenient::option")]
    total_input_tokens: Option<u64>,
    /// Share of the auto-compact window, or of the full window when auto-compact is off.
    /// Before v2.1.336, always of the full window.
    #[serde(default, deserialize_with = "lenient::option")]
    used_percentage: Option<f64>,
    /// Null before the first API call, and again after `/compact`.
    #[serde(default, deserialize_with = "lenient::option")]
    current_usage: Option<CurrentUsage>,
}

#[derive(Deserialize)]
struct CurrentUsage {
    #[serde(default, deserialize_with = "lenient::option")]
    cache_read_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Effort {
    #[serde(default, deserialize_with = "lenient::option")]
    level: Option<String>,
}

#[derive(Deserialize)]
struct Thinking {
    #[serde(default, deserialize_with = "lenient::option")]
    enabled: Option<bool>,
}

/// Claude.ai subscribers only, after the first API response.
#[derive(Deserialize)]
struct RateLimits {
    #[serde(default, deserialize_with = "lenient::option")]
    five_hour: Option<RateWindow>,
    #[serde(default, deserialize_with = "lenient::option")]
    seven_day: Option<RateWindow>,
    /// Behind a Claude apps gateway only; may exceed 100%.
    #[serde(default, deserialize_with = "lenient::option")]
    spend_limit: Option<RateWindow>,
}

/// Main-conversation prompt cache statistics, after the first API response.
#[derive(Deserialize)]
struct PromptCache {
    #[serde(default, deserialize_with = "lenient::option")]
    warm: Option<bool>,
    /// False when caching is off or the provider doesn't report it.
    #[serde(default, deserialize_with = "lenient::option")]
    caching_observed: Option<bool>,
    #[serde(default, deserialize_with = "lenient::option")]
    ttl: Option<String>,
    /// Null while cold.
    #[serde(default, deserialize_with = "lenient::option")]
    expires_at: Option<u64>,
    /// Cache reads as a fraction of all input, 0 to 1.
    #[serde(default, deserialize_with = "lenient::option")]
    hit_ratio: Option<f64>,
    /// Null right after a compaction until the next request.
    #[serde(default, deserialize_with = "lenient::option")]
    recache_tokens_if_cold: Option<u64>,
    /// Requests this session that rebuilt content the cache already held.
    #[serde(default, deserialize_with = "lenient::option")]
    misses: Option<u64>,
    /// Tokens those requests wrote to the cache.
    #[serde(default, deserialize_with = "lenient::option")]
    miss_recache_tokens: Option<u64>,
    /// Unix seconds of the most recent miss.
    #[serde(default, deserialize_with = "lenient::option")]
    last_miss_at: Option<u64>,
    /// Likely cause of that miss (v2.1.260+).
    #[serde(default, deserialize_with = "lenient::option")]
    last_miss_cause: Option<MissCause>,
}

#[derive(Deserialize)]
struct MissCause {
    /// e.g. `tools_changed`, `system_prompt_changed`, `ttl_expired_5m`, `likely_server_side`.
    #[serde(default, deserialize_with = "lenient::vec")]
    causes: Vec<String>,
}

#[derive(Deserialize)]
struct RateWindow {
    #[serde(default, deserialize_with = "lenient::option")]
    used_percentage: Option<f64>,
    #[serde(default, deserialize_with = "lenient::option")]
    resets_at: Option<u64>,
    /// `spend_limit` only (v2.1.284+): spend so far and the limit, in USD. Fetched
    /// separately, so they can lag `used_percentage` by a few minutes.
    #[serde(default, deserialize_with = "lenient::option")]
    used_usd: Option<f64>,
    #[serde(default, deserialize_with = "lenient::option")]
    limit_usd: Option<f64>,
}

#[derive(Deserialize)]
struct Agent {
    #[serde(default, deserialize_with = "lenient::option")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct Pr {
    #[serde(default, deserialize_with = "lenient::option")]
    number: Option<u64>,
    #[serde(default, deserialize_with = "lenient::option")]
    url: Option<String>,
    #[serde(default, deserialize_with = "lenient::option")]
    review_state: Option<String>,
    /// `mr` for a GitLab merge request, absent for GitHub.
    #[serde(default, deserialize_with = "lenient::option")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Worktree {
    #[serde(default, deserialize_with = "lenient::option")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient::option")]
    branch: Option<String>,
    #[serde(default, deserialize_with = "lenient::option")]
    original_branch: Option<String>,
}

fn get_git_branch(dir: &str) -> Option<String> {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    };

    git(&["branch", "--show-current"]).or_else(|| {
        // Detached HEAD: fall back to the short commit hash
        git(&["rev-parse", "--short", "HEAD"]).map(|hash| format!("HEAD@{hash}"))
    })
}

/// Last component of the workspace directory.
fn dir_name(input: &Input) -> &str {
    Path::new(&input.workspace.current_dir)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&input.workspace.current_dir)
}

/// Priorities for a row too wide for the terminal: the lowest is dropped first. Each row
/// ranks its own sections, and the directory and the model are never dropped.
mod priority {
    pub const SESSION_NAME: u8 = 0;
    pub const UPDATE: u8 = 1;
    pub const ACCOUNT: u8 = 2;
    pub const WORKTREE: u8 = 3;
    pub const PR: u8 = 4;
    pub const BRANCH: u8 = 5;

    pub const LINES: u8 = 0;
    pub const DURATION: u8 = 1;
    pub const AGENT: u8 = 2;
    pub const COST: u8 = 3;
    pub const SEVEN_DAY: u8 = 4;
    pub const CACHE: u8 = 5;
    pub const SPEND: u8 = 6;
    pub const FIVE_HOUR: u8 = 7;
    pub const CONTEXT: u8 = 8;
}

/// First row: where the work is happening. Session name sits on the right.
fn location_sections(input: &Input) -> (Vec<Section>, Vec<Section>) {
    let mut sections = Vec::new();

    // Directory name, linked to the remote repository when one is known
    let repo_url = input.workspace.repo.as_ref().and_then(|repo| {
        match (&repo.host, &repo.owner, &repo.name) {
            (Some(host), Some(owner), Some(name)) => Some(format!("https://{host}/{owner}/{name}")),
            _ => None,
        }
    });
    sections.push(Section::new(dir_name(input), BLUE, WHITE).link(repo_url));

    // Git branch: from the worktree payload when available, else ask git
    let branch = input
        .worktree
        .as_ref()
        .and_then(|w| w.branch.clone())
        .or_else(|| get_git_branch(&input.workspace.current_dir));
    if let Some(branch) = branch {
        sections.push(
            Section::new(format!("\u{e0a0} {branch}"), GREEN, WHITE).priority(priority::BRANCH),
        );
    }

    // Worktree: `--worktree` session, or a plain linked git worktree
    let worktree_name = input
        .worktree
        .as_ref()
        .and_then(|w| w.name.clone())
        .or_else(|| input.workspace.git_worktree.clone());
    if let Some(name) = worktree_name {
        let mut text = format!("\u{29c9} {name}");
        if let Some(original) = input
            .worktree
            .as_ref()
            .and_then(|w| w.original_branch.as_ref())
        {
            let _ = write!(text, " \u{2190} {original}");
        }
        sections.push(Section::new(text, TEAL, WHITE).priority(priority::WORKTREE));
    }

    // Open pull request for the current branch
    if let Some(pr) = &input.pr {
        let is_mr = pr.kind.as_deref() == Some("mr");
        let mut text = match (pr.number, is_mr) {
            (Some(number), true) => format!("MR !{number}"),
            (Some(number), false) => format!("PR #{number}"),
            (None, true) => "MR".to_string(),
            (None, false) => "PR".to_string(),
        };
        let (bg, fg) = match pr.review_state.as_deref() {
            Some("approved") => (GREEN, WHITE),
            Some("changes_requested") => (RED, WHITE),
            Some("pending") => (YELLOW, render::BLACK),
            _ => (SLATE, WHITE),
        };
        if let Some(state) = &pr.review_state {
            let _ = write!(text, " {}", state.replace('_', " "));
        }
        sections.push(
            Section::new(text, bg, fg)
                .link(pr.url.clone())
                .priority(priority::PR),
        );
    }

    // Session name, when one was set explicitly or generated
    let right = input
        .session_name
        .as_ref()
        .map(|name| Section::new(name.clone(), SLATE, WHITE).priority(priority::SESSION_NAME))
        .into_iter()
        .collect();

    (sections, right)
}

/// Second row: model state and context on the left, spend and rate limits on the right.
///
/// `now` is Unix epoch seconds, passed in so the countdowns are deterministic under test.
fn session_sections(input: &Input, now: u64) -> (Vec<Section>, Vec<Section>) {
    let mut sections = Vec::new();
    // Pinned to the right edge, so they hold a fixed position as the left side grows
    let mut right = Vec::new();

    // Model, with fast mode / thinking / effort markers
    let mut model_text = input.model.display_name.clone();
    if input.fast_mode == Some(true) {
        model_text.push_str(" \u{26a1}");
    }
    if input.thinking.as_ref().and_then(|t| t.enabled) == Some(true) {
        model_text.push_str(" \u{273b}");
    }
    if let Some(level) = input.effort.as_ref().and_then(|e| e.level.as_ref()) {
        let _ = write!(model_text, " {level}");
    }
    sections.push(Section::new(model_text, GRAY, WHITE));

    // Named agent (`--agent` or agent settings)
    if let Some(name) = input.agent.as_ref().and_then(|a| a.name.as_ref()) {
        sections.push(Section::new(name.clone(), ORANGE, WHITE).priority(priority::AGENT));
    }

    if let Some(cost) = &input.cost {
        // Session cost
        if let Some(usd) = cost.total_cost_usd
            && usd >= 0.01
        {
            right.push(Section::new(format!("${usd:.2}"), PURPLE, WHITE).priority(priority::COST));
        }

        // Lines changed this session
        let added = cost.total_lines_added.unwrap_or(0);
        let removed = cost.total_lines_removed.unwrap_or(0);
        if added > 0 || removed > 0 {
            sections.push(
                Section::new(format!("+{added}/-{removed}"), OLIVE, WHITE)
                    .priority(priority::LINES),
            );
        }

        // Wall-clock session duration
        if let Some(ms) = cost.total_duration_ms
            && ms >= 1_000
        {
            right.push(
                Section::new(fmt_duration_ms(ms), INDIGO, WHITE).priority(priority::DURATION),
            );
        }
    }

    // Context window usage
    if let Some(cw) = &input.context_window
        && let Some(pct) = cw.used_percentage
    {
        let (bg, fg) = usage_colors(pct);
        let mut text = format!("{}%", pct.round() as u64);
        // Without the window size: the percentage may be of the smaller auto-compact window
        if let Some(used) = cw.total_input_tokens {
            let _ = write!(text, " {}", fmt_tokens(used));
        }
        if let Some(cached) = cw
            .current_usage
            .as_ref()
            .and_then(|u| u.cache_read_input_tokens)
            && cached > 0
        {
            let _ = write!(text, " \u{21ba}{}", fmt_tokens(cached));
        }
        if input.exceeds_200k_tokens == Some(true) {
            text.push_str(" 200k+");
        }
        sections.push(Section::new(text, bg, fg).priority(priority::CONTEXT));
    }

    if let Some(cache) = &input.prompt_cache {
        sections.extend(prompt_cache_section(cache, now).map(|s| s.priority(priority::CACHE)));
    }

    // Subscription rate limits
    if let Some(limits) = &input.rate_limits {
        if let Some(window) = &limits.five_hour {
            right.extend(
                rate_limit_section("5h", window, now).map(|s| s.priority(priority::FIVE_HOUR)),
            );
        }
        if let Some(window) = &limits.seven_day {
            right.extend(
                rate_limit_section("7d", window, now).map(|s| s.priority(priority::SEVEN_DAY)),
            );
        }
        if let Some(window) = &limits.spend_limit {
            right.extend(
                rate_limit_section("spend", window, now).map(|s| s.priority(priority::SPEND)),
            );
        }
    }

    (sections, right)
}

fn rate_limit_section(label: &str, window: &RateWindow, now: u64) -> Option<Section> {
    let pct = window.used_percentage?;
    // Dollars when the gateway reports them; the color still follows the fresher percentage
    let usage = match (window.used_usd, window.limit_usd) {
        (Some(used), Some(limit)) if limit > 0.0 => {
            format!("{}/{}", fmt_usd(used), fmt_usd(limit))
        }
        _ => format!("{}%", pct.round() as u64),
    };
    let mut text = format!("{label} {usage}");

    if let Some(resets_at) = window.resets_at
        && resets_at > now
    {
        let _ = write!(text, " ({})", fmt_duration_secs(resets_at - now));
    }

    let (bg, fg) = usage_colors(pct);
    Some(Section::new(text, bg, fg))
}

/// Whole dollars, or cents below $10 where they still matter: `$271`, `$4.20`.
fn fmt_usd(usd: f64) -> String {
    if usd < 10.0 {
        format!("${usd:.2}")
    } else {
        format!("${usd:.0}")
    }
}

/// Cache countdown: seconds in the last minute, whole minutes before that.
///
/// Between events the line only redraws on `refreshInterval`, so seconds would be false precision.
fn fmt_cache_countdown(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m", secs / 60)
    }
}

/// Likely cause of the last miss, while the last request is that miss.
///
/// A miss rewrites the cache, so it shows on a warm cache, and a cold cache is an idle
/// expiry the last cause doesn't explain. `expires_at` is the last request's time plus
/// the TTL, rounded up, and `last_miss_at` is rounded down, so they agree within a second.
fn last_request_miss_cause(cache: &PromptCache, ttl_secs: u64) -> Option<&str> {
    let last_request_at = cache.expires_at?.checked_sub(ttl_secs)?;
    if last_request_at.saturating_sub(cache.last_miss_at?) > 1 {
        return None;
    }
    cache
        .last_miss_cause
        .as_ref()?
        .causes
        .first()
        .map(String::as_str)
}

/// Seconds until a warm cache expires. The payload can be stale by the time it renders,
/// so expiry is checked locally too.
fn cache_remaining(cache: &PromptCache, now: u64) -> Option<u64> {
    cache
        .expires_at
        .filter(|&expires_at| cache.warm == Some(true) && expires_at > now)
        .map(|expires_at| expires_at - now)
}

fn cache_ttl_secs(cache: &PromptCache) -> u64 {
    match cache.ttl.as_deref() {
        Some("1h") => 3_600,
        _ => 300,
    }
}

/// Misses this session and the tokens they re-cached: ` \u{2717}3 120k`. Empty without a miss.
fn cache_miss_total(cache: &PromptCache) -> String {
    let Some(misses) = cache.misses.filter(|&misses| misses > 0) else {
        return String::new();
    };
    let mut text = format!(" \u{2717}{misses}");
    if let Some(tokens) = cache.miss_recache_tokens
        && tokens > 0
    {
        let _ = write!(text, " {}", fmt_tokens(tokens));
    }
    text
}

/// Warm: hit ratio and time until the cached prefix expires. Cold: what the next request re-caches.
/// Both end with the session's misses.
fn prompt_cache_section(cache: &PromptCache, now: u64) -> Option<Section> {
    if cache.caching_observed != Some(true) {
        return None;
    }

    let Some(remaining) = cache_remaining(cache, now) else {
        let mut text = "cache cold".to_string();
        if let Some(tokens) = cache.recache_tokens_if_cold
            && tokens > 0
        {
            let _ = write!(text, " \u{21bb}{}", fmt_tokens(tokens));
        }
        text.push_str(&cache_miss_total(cache));
        return Some(Section::new(text, SLATE, WHITE));
    };

    let ttl_secs = cache_ttl_secs(cache);

    let mut text = "cache".to_string();
    if let Some(ratio) = cache.hit_ratio {
        let _ = write!(text, " {}%", (ratio * 100.0).round() as u64);
    }
    let _ = write!(text, " {}", fmt_cache_countdown(remaining));
    text.push_str(&cache_miss_total(cache));
    if let Some(cause) = last_request_miss_cause(cache, ttl_secs) {
        let _ = write!(text, " miss: {}", cause.replace('_', " "));
    }

    // Yellow in the last fifth of the TTL: send soon or pay to rebuild
    let (bg, fg) = if remaining * 5 <= ttl_secs {
        (YELLOW, render::BLACK)
    } else {
        (CYAN, WHITE)
    };
    Some(Section::new(text, bg, fg))
}

/// Title and body of the desktop notification, while a warm cache is within `lead` seconds
/// of expiring. Never when `lead` spans the whole TTL, which would fire after every request.
fn cache_expiry_alert(input: &Input, now: u64, lead: u64) -> Option<(String, String)> {
    let cache = input.prompt_cache.as_ref()?;
    let remaining = cache_remaining(cache, now)?;
    if cache.caching_observed != Some(true) || remaining > lead || lead >= cache_ttl_secs(cache) {
        return None;
    }

    let title = format!("Prompt cache expires in {}", fmt_cache_countdown(remaining));
    let mut body = input
        .session_name
        .clone()
        .unwrap_or_else(|| dir_name(input).to_string());
    if let Some(tokens) = cache.recache_tokens_if_cold
        && tokens > 0
    {
        let _ = write!(body, " \u{b7} {} tokens to re-cache", fmt_tokens(tokens));
    }
    Some((title, body))
}

/// Desktop notification, once per expiry, when `CLAUDE_STATUSLINE_CACHE_NOTIFY` asks for one.
fn notify_cache_expiry(input: &Input, now: u64) {
    let var = |name: &str| std::env::var(name).ok();
    let Some(lead) = notify::lead_secs(var) else {
        return;
    };
    let Some((title, body)) = cache_expiry_alert(input, now, lead) else {
        return;
    };
    let (Some(expires_at), Some(dir)) = (
        input.prompt_cache.as_ref().and_then(|c| c.expires_at),
        update::config_dir(var),
    ) else {
        return;
    };
    let session_id = input.session_id.as_deref().unwrap_or_default();
    if notify::claim(&dir.join(notify::MARKER_DIR), expires_at, session_id, now) {
        notify::send(&title, &body);
    }
}

/// Newer release than this build, from the once-a-day check's cache.
fn update_notice(now: u64) -> Option<Section> {
    let var = |name: &str| std::env::var(name).ok();
    if !update::enabled(var) {
        return None;
    }
    let latest = update::latest_release(&update::cache_path(var)?, now)?;
    update::notice(&latest, env!("CARGO_PKG_VERSION")).map(|s| s.priority(priority::UPDATE))
}

/// Claude account in use, when `CLAUDE_STATUSLINE_ACCOUNT` asks for it.
fn account_section(var: impl Fn(&str) -> Option<String> + Copy) -> Option<Section> {
    let show = account::show(var)?;
    let label = account::label(&account::config_files(var), show)?;
    Some(Section::new(format!("\u{f007} {label}"), PURPLE, WHITE).priority(priority::ACCOUNT))
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut input_str = String::new();
    std::io::stdin().read_to_string(&mut input_str)?;
    let input: Input = serde_json::from_str(&input_str)?;
    let now = unix_now();

    let (left, mut right) = location_sections(&input);
    right.extend(account_section(|name| std::env::var(name).ok()));
    right.extend(update_notice(now));
    if !left.is_empty() || !right.is_empty() {
        println!("{}", format_row(left, right));
    }

    let (left, right) = session_sections(&input, now);
    if !left.is_empty() || !right.is_empty() {
        println!("{}", format_row(left, right));
    }

    notify_cache_expiry(&input, now);
    Ok(())
}

fn main() {
    // Claude Code passes no arguments, so these never shadow a real render
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--version" | "-V") => {
            println!("{} {}", env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(update::CHECK_FLAG) => {
            // Detached with stderr discarded, so a failed check just waits for tomorrow;
            // the message is for running it by hand
            if let Some(path) = args.next()
                && let Err(error) = update::check(Path::new(&path))
            {
                eprintln!("claude_statusline: update check failed: {error}");
            }
            return;
        }
        _ => {}
    }

    // Keep a visible placeholder on screen; the reason goes to stderr, which `claude --debug` logs.
    if let Err(error) = run() {
        eprintln!("claude_statusline: {error}");
        println!("[statusline]");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::{BLACK, format_row_within, format_sections, group_width, strip_ansi};
    use serde_json::{Value, json};
    use unicode_width::UnicodeWidthStr as _;

    const NOW: u64 = 1_750_000_000;

    /// The two required fields, plus `extra` merged in at the top level.
    fn input(extra: Value) -> Input {
        let mut payload = json!({
            // Nonexistent, so the git fallback finds nothing
            "workspace": { "current_dir": "/nonexistent/demo" },
            "model": { "display_name": "Opus" },
        });
        if let (Value::Object(base), Value::Object(extra)) = (&mut payload, extra) {
            base.extend(extra);
        }
        serde_json::from_value(payload).expect("payload parses")
    }

    fn texts(sections: &[Section]) -> Vec<&str> {
        sections.iter().map(|s| s.text.as_str()).collect()
    }

    fn cache(fields: Value) -> Section {
        let mut extra = json!({});
        extra["prompt_cache"] = fields;
        let input = input(extra);
        prompt_cache_section(input.prompt_cache.as_ref().expect("prompt_cache"), NOW)
            .expect("cache section")
    }

    #[test]
    fn context_shows_the_tokens_used_without_the_window_size() {
        // 74.5k of a 1M window, but 46% of the auto-compact window
        let input = input(json!({ "context_window": {
            "used_percentage": 46.4, "total_input_tokens": 74_500,
            "context_window_size": 1_000_000,
            "current_usage": { "cache_read_input_tokens": 61_000 },
        }}));
        let (left, _) = session_sections(&input, NOW);
        assert_eq!(left[1].text, "46% 74k \u{21ba}61k");
    }

    #[test]
    fn warm_cache_shows_hit_ratio_and_whole_minutes() {
        let section = cache(json!({
            "warm": true, "caching_observed": true, "ttl": "1h",
            "expires_at": NOW + 2_520, "hit_ratio": 0.91,
        }));
        assert_eq!(section.text, "cache 91% 42m");
        assert_eq!(section.bg, CYAN);
    }

    #[test]
    fn cache_turns_yellow_in_the_last_fifth_of_its_ttl() {
        let at = |remaining: u64| {
            cache(json!({
                "warm": true, "caching_observed": true, "ttl": "5m",
                "expires_at": NOW + remaining,
            }))
        };
        assert_eq!(at(61).bg, CYAN);
        assert_eq!(at(60).bg, YELLOW);
        assert_eq!(at(60).text, "cache 1m");
        assert_eq!(at(40).text, "cache 40s");
        assert_eq!(at(40).fg, BLACK);
    }

    #[test]
    fn expired_cache_is_cold_even_when_the_payload_says_warm() {
        let section = cache(json!({
            "warm": true, "caching_observed": true, "ttl": "5m",
            "expires_at": NOW - 10, "hit_ratio": 0.8, "recache_tokens_if_cold": 61_000,
        }));
        assert_eq!(section.text, "cache cold \u{21bb}61k");
        assert_eq!(section.bg, SLATE);

        let unknown_size =
            cache(json!({ "warm": false, "caching_observed": true, "expires_at": null }));
        assert_eq!(unknown_size.text, "cache cold");
    }

    #[test]
    fn miss_cause_shows_until_the_next_request() {
        // 5m TTL: the last request was at NOW - 60, as `expires_at` and `last_miss_at` round
        let after_miss = |last_miss_at: u64| {
            cache(json!({
                "warm": true, "caching_observed": true, "ttl": "5m",
                "expires_at": NOW + 240, "hit_ratio": 0.62,
                "last_miss_at": last_miss_at,
                "last_miss_cause": { "causes": ["tools_changed", "unknown"], "tools_added": 2 },
            }))
        };
        assert_eq!(
            after_miss(NOW - 61).text,
            "cache 62% 4m miss: tools changed"
        );
        assert_eq!(
            after_miss(NOW - 60).text,
            "cache 62% 4m miss: tools changed"
        );
        // An earlier miss, followed by a request that hit
        assert_eq!(after_miss(NOW - 62).text, "cache 62% 4m");

        // Expired since the miss: idle time, not the miss, is why it is cold now
        let cold = cache(json!({
            "warm": false, "caching_observed": true, "ttl": "5m", "expires_at": NOW - 10,
            "last_miss_at": NOW - 310, "last_miss_cause": { "causes": ["model_changed"] },
        }));
        assert_eq!(cold.text, "cache cold");
    }

    #[test]
    fn cache_misses_add_up_over_the_session() {
        let with = |misses: Value, tokens: Value| {
            cache(json!({
                "warm": true, "caching_observed": true, "ttl": "1h",
                "expires_at": NOW + 2_520, "hit_ratio": 0.91,
                "misses": misses, "miss_recache_tokens": tokens,
            }))
            .text
        };
        assert_eq!(
            with(json!(3), json!(120_000)),
            "cache 91% 42m \u{2717}3 120k"
        );
        assert_eq!(with(json!(1), Value::Null), "cache 91% 42m \u{2717}1");
        assert_eq!(with(json!(0), json!(0)), "cache 91% 42m");
        assert_eq!(with(json!("many"), json!(120_000)), "cache 91% 42m");

        let just_missed = cache(json!({
            "warm": true, "caching_observed": true, "ttl": "5m", "expires_at": NOW + 240,
            "misses": 2, "miss_recache_tokens": 80_000,
            "last_miss_at": NOW - 60, "last_miss_cause": { "causes": ["tools_changed"] },
        }));
        assert_eq!(
            just_missed.text,
            "cache 4m \u{2717}2 80k miss: tools changed"
        );

        let cold = cache(json!({
            "warm": false, "caching_observed": true, "recache_tokens_if_cold": 45_000,
            "misses": 3, "miss_recache_tokens": 120_000,
        }));
        assert_eq!(cold.text, "cache cold \u{21bb}45k \u{2717}3 120k");
    }

    #[test]
    fn cache_is_hidden_when_caching_is_not_observed() {
        let input = input(json!({ "prompt_cache": { "warm": false, "caching_observed": false } }));
        assert!(prompt_cache_section(input.prompt_cache.as_ref().unwrap(), NOW).is_none());
    }

    #[test]
    fn cache_alert_fires_only_within_the_lead_time() {
        let alert = |extra: Value, lead| cache_expiry_alert(&input(extra), NOW, lead);
        let warm = |remaining: u64, ttl: &str| {
            json!({ "prompt_cache": {
                "warm": true, "caching_observed": true, "ttl": ttl,
                "expires_at": NOW + remaining, "recache_tokens_if_cold": 45_000,
            }})
        };
        let fired = |title: &str, body: &str| Some((title.to_string(), body.to_string()));

        assert_eq!(
            alert(warm(600, "1h"), 600),
            fired(
                "Prompt cache expires in 10m",
                "demo \u{b7} 45k tokens to re-cache"
            )
        );
        assert_eq!(alert(warm(601, "1h"), 600), None);
        assert_eq!(
            alert(warm(40, "5m"), 120),
            fired(
                "Prompt cache expires in 40s",
                "demo \u{b7} 45k tokens to re-cache"
            )
        );
        // A lead time spanning the TTL would fire right after every request
        assert_eq!(alert(warm(240, "5m"), 600), None);
        assert_eq!(alert(warm(240, "5m"), 300), None);

        let mut named = warm(300, "1h");
        named["session_name"] = json!("my-session");
        named["prompt_cache"]["recache_tokens_if_cold"] = Value::Null;
        assert_eq!(
            alert(named, 600),
            fired("Prompt cache expires in 5m", "my-session")
        );

        let cold = json!({ "prompt_cache": {
            "warm": false, "caching_observed": true, "ttl": "1h", "expires_at": null,
        }});
        assert_eq!(alert(cold, 600), None);
        let mut stale = warm(0, "1h");
        stale["prompt_cache"]["expires_at"] = json!(NOW - 1);
        assert_eq!(alert(stale, 600), None);
    }

    #[test]
    fn cache_notify_lead_time_is_in_whole_minutes() {
        let set = |value: &'static str| move |_: &str| Some(value.to_string());
        assert_eq!(notify::lead_secs(set("10")), Some(600));
        assert_eq!(notify::lead_secs(set(" 3 ")), Some(180));
        for off in ["0", "", "off", "-5", "1.5", "99999999999999999999"] {
            assert_eq!(notify::lead_secs(set(off)), None, "{off:?}");
        }
        assert_eq!(notify::lead_secs(|_: &str| None), None);
    }

    #[test]
    fn cache_notify_claims_once_per_expiry_and_session() {
        let dir =
            std::env::temp_dir().join(format!("claude_statusline-claim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let markers = || {
            let mut names: Vec<String> = std::fs::read_dir(&dir)
                .expect("marker directory")
                .map(|entry| {
                    entry
                        .expect("entry")
                        .file_name()
                        .into_string()
                        .expect("utf-8")
                })
                .collect();
            names.sort();
            names
        };

        assert!(notify::claim(&dir, NOW + 600, "s1", NOW));
        assert!(!notify::claim(&dir, NOW + 600, "s1", NOW + 15));
        assert!(notify::claim(&dir, NOW + 600, "s2", NOW + 15));
        // A new request moved the expiry: notify again, and drop the markers it outlived
        assert!(notify::claim(&dir, NOW + 3_000, "s1", NOW + 700));
        assert_eq!(markers(), [format!("{}-s1", NOW + 3_000)]);
        // Nothing in the session id reaches outside the directory
        assert!(notify::claim(&dir, NOW + 3_000, "../x/y", NOW + 700));
        assert_eq!(
            markers(),
            [format!("{}-s1", NOW + 3_000), format!("{}-xy", NOW + 3_000)]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rate_limits_show_time_until_reset_and_spend_can_pass_100() {
        let input = input(json!({ "rate_limits": {
            "five_hour": { "used_percentage": 23.5, "resets_at": NOW + 7_980 },
            "seven_day": { "used_percentage": 41.2, "resets_at": NOW - 1 },
            "spend_limit": { "used_percentage": 104.2, "resets_at": NOW + 12 * 86_400 },
        }}));
        let (_, right) = session_sections(&input, NOW);
        assert_eq!(
            texts(&right),
            ["5h 24% (2h13m)", "7d 41%", "spend 104% (12d0h)"]
        );
        assert_eq!(right[2].bg, RED);
    }

    #[test]
    fn spend_limit_shows_dollars_when_the_gateway_reports_them() {
        let spend = |window: Value| {
            let input = input(json!({ "rate_limits": { "spend_limit": window } }));
            let (_, right) = session_sections(&input, NOW);
            (right[0].text.clone(), right[0].bg)
        };
        // Colored by the percentage, which is fresher than the dollar amounts
        assert_eq!(
            spend(json!({
                "used_percentage": 62.8, "resets_at": NOW + 12 * 86_400,
                "used_usd": 271.4, "limit_usd": 500.0, "period": "monthly",
            })),
            ("spend $271/$500 (12d0h)".to_string(), YELLOW)
        );
        assert_eq!(
            spend(json!({ "used_percentage": 21.0, "used_usd": 4.2, "limit_usd": 20 })),
            ("spend $4.20/$20".to_string(), GREEN)
        );
        // Older gateways send the percentage alone
        assert_eq!(
            spend(json!({ "used_percentage": 21.0, "used_usd": 4.2 })).0,
            "spend 21%"
        );
    }

    #[test]
    fn model_section_carries_fast_thinking_and_effort_markers() {
        let input = input(json!({
            "fast_mode": true, "thinking": { "enabled": true }, "effort": { "level": "high" },
            "cost": { "total_cost_usd": 0.004, "total_duration_ms": 999 },
        }));
        let (left, right) = session_sections(&input, NOW);
        assert_eq!(texts(&left), ["Opus \u{26a1} \u{273b} high"]);
        // Sub-cent cost and sub-second duration are noise
        assert!(right.is_empty());
    }

    #[test]
    fn gitlab_merge_requests_use_the_mr_label() {
        let mr = input(json!({ "pr": { "number": 42, "kind": "mr", "review_state": "draft" } }));
        let (left, _) = location_sections(&mr);
        assert_eq!(texts(&left), ["demo", "MR !42 draft"]);
        assert_eq!(left[1].bg, SLATE);

        let pr = input(json!({ "pr": { "number": 7, "review_state": "approved" } }));
        let (left, _) = location_sections(&pr);
        assert_eq!(left[1].text, "PR #7 approved");
        assert_eq!(left[1].bg, GREEN);
    }

    #[test]
    fn fields_with_unexpected_types_are_dropped_not_fatal() {
        let input = input(json!({
            "cost": "oops",
            "fast_mode": "yes",
            "effort": { "level": 3 },
            "prompt_cache": [1, 2],
            "context_window": {
                "used_percentage": 37, "total_input_tokens": "many",
            },
            "rate_limits": {
                "five_hour": { "used_percentage": "high", "resets_at": NOW + 60 },
                "seven_day": { "used_percentage": 41.2, "resets_at": 1.5e9 },
            },
            "pr": { "number": "42", "url": "https://example.com/pr/42" },
        }));
        let (left, right) = session_sections(&input, NOW);
        assert_eq!(texts(&left), ["Opus", "37%"]);
        assert_eq!(texts(&right), ["7d 41%"]);

        let (left, _) = location_sections(&input);
        assert_eq!(texts(&left), ["demo", "PR"]);
    }

    #[test]
    fn update_notice_shows_only_for_a_newer_release() {
        let notice = update::notice("v1.2.0", "1.1.9").expect("newer");
        assert_eq!(notice.text, "\u{2191} v1.2.0");
        assert_eq!(
            notice.url.as_deref(),
            Some("https://github.com/gdarmont/claude_statusline#install-or-update")
        );
        // Compared as numbers, not strings
        assert!(update::notice("v1.10.0", "1.9.0").is_some());
        assert!(update::notice("v1.1.9", "1.1.9").is_none());
        assert!(update::notice("v1.0.0", "1.1.9").is_none());
        assert!(update::notice("garbage", "1.1.9").is_none());
    }

    #[test]
    fn versions_parse_strictly() {
        assert_eq!(update::parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(update::parse_version("1.2.3"), Some((1, 2, 3)));
        for bad in [
            "v1.2",
            "v1.2.3.4",
            "v1.2.3-rc1",
            "v1.+2.3",
            "v1..3",
            "",
            "v1.2.3\x1b[0m",
        ] {
            assert_eq!(update::parse_version(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn update_check_runs_once_a_day() {
        assert!(update::is_due(None, NOW));
        assert!(!update::is_due(Some(NOW - 86_399), NOW));
        assert!(update::is_due(Some(NOW - 86_400), NOW));
        // Cache stamped ahead of the clock: wait rather than check on every render
        assert!(!update::is_due(Some(NOW + 60), NOW));
    }

    #[test]
    fn update_check_respects_opt_outs() {
        let with = |pairs: &'static [(&str, &str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_string())
            }
        };
        assert!(update::enabled(with(&[])));
        assert!(update::enabled(with(&[(
            "CLAUDE_STATUSLINE_UPDATE_CHECK",
            "1"
        )])));
        assert!(!update::enabled(with(&[(
            "CLAUDE_STATUSLINE_UPDATE_CHECK",
            "0"
        )])));
        assert!(!update::enabled(with(&[(
            "CLAUDE_STATUSLINE_UPDATE_CHECK",
            "off"
        )])));
        assert!(!update::enabled(with(&[(
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
            "1"
        )])));
        assert!(update::enabled(with(&[(
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
            "0"
        )])));

        assert_eq!(
            update::cache_path(with(&[("HOME", "/home/u")])),
            Some("/home/u/.claude/claude_statusline.update".into())
        );
        assert_eq!(
            update::cache_path(with(&[("HOME", "/home/u"), ("CLAUDE_CONFIG_DIR", "/cfg")])),
            Some("/cfg/claude_statusline.update".into())
        );
        assert_eq!(update::cache_path(with(&[])), None);
    }

    #[test]
    fn account_display_is_opt_in() {
        let set = |value: &'static str| move |_: &str| Some(value.to_string());
        assert_eq!(account::show(|_: &str| None), None);
        for off in ["", "0", "false", "no", " OFF "] {
            assert_eq!(account::show(set(off)), None, "{off:?}");
        }
        assert_eq!(account::show(set("email")), Some(account::Show::Email));
        assert_eq!(account::show(set("1")), Some(account::Show::Email));
        assert_eq!(account::show(set("Org")), Some(account::Show::Org));
    }

    #[test]
    fn account_is_read_where_claude_code_keeps_its_config() {
        let files = |pairs: &'static [(&str, &str)]| {
            account::config_files(move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_string())
            })
        };
        let paths = |paths: [&str; 2]| paths.map(std::path::PathBuf::from);
        assert_eq!(
            files(&[("HOME", "/home/u")]),
            paths(["/home/u/.claude/.config.json", "/home/u/.claude.json"])
        );
        assert_eq!(
            files(&[("HOME", "/home/u"), ("CLAUDE_CONFIG_DIR", "/cfg")]),
            paths(["/cfg/.config.json", "/cfg/.claude.json"])
        );
        assert_eq!(
            files(&[
                ("HOME", "/home/u"),
                ("CLAUDE_CODE_CUSTOM_OAUTH_URL", "https://sso")
            ]),
            paths([
                "/home/u/.claude/.config.json",
                "/home/u/.claude-custom-oauth.json"
            ])
        );
        assert_eq!(files(&[]), Vec::<std::path::PathBuf>::new());
    }

    #[test]
    fn account_section_shows_the_logged_in_account() {
        let dir =
            std::env::temp_dir().join(format!("claude_statusline-account-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("config directory");
        let config = dir.to_str().expect("utf-8 path");
        let shown = |show: &'static str| {
            account_section(move |name: &str| match name {
                "CLAUDE_CONFIG_DIR" => Some(config.to_string()),
                "CLAUDE_STATUSLINE_ACCOUNT" => Some(show.to_string()),
                _ => None,
            })
            .map(|section| section.text)
        };
        let write = |name: &str, contents: &str| {
            std::fs::write(dir.join(name), contents).expect("config file");
        };

        assert_eq!(shown("email"), None);

        write(
            ".claude.json",
            r#"{ "numStartups": 3, "oauthAccount": {
                "emailAddress": "me@work.com", "organizationName": "Work" } }"#,
        );
        assert_eq!(shown("email").as_deref(), Some("\u{f007} me@work.com"));
        assert_eq!(shown("org").as_deref(), Some("\u{f007} Work"));
        assert_eq!(shown("off"), None);

        // A personal plan's organization is named after its email
        write(
            ".claude.json",
            r#"{ "oauthAccount": {
                "emailAddress": "me@home.com", "organizationName": "me@home.com's Organization" } }"#,
        );
        assert_eq!(shown("org").as_deref(), Some("\u{f007} me@home.com"));

        // A legacy config file takes over once it has content
        write(".config.json", "");
        assert_eq!(shown("email").as_deref(), Some("\u{f007} me@home.com"));
        write(
            ".config.json",
            r#"{ "oauthAccount": { "emailAddress": "old@home.com" } }"#,
        );
        assert_eq!(shown("org").as_deref(), Some("\u{f007} old@home.com"));

        // No login (an API key or a cloud provider), or a file caught mid-write: hidden
        for contents in [
            r#"{ "oauthAccount": null }"#,
            r#"{ "oauthAccount": { "emailAddress": 42 } }"#,
            r#"{ "oauthAcc"#,
        ] {
            write(".config.json", contents);
            assert_eq!(shown("email"), None, "{contents}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn required_fields_stay_strict() {
        let missing_model = json!({ "workspace": { "current_dir": "/tmp" } });
        assert!(serde_json::from_value::<Input>(missing_model).is_err());
    }

    #[test]
    fn round_caps_keep_the_terminal_background() {
        let row = format_sections(&[Section::new("Opus", BLUE, WHITE)]);
        assert!(
            row.starts_with("\x1b[0m\x1b[38;2;52;86;164m\u{e0b6}\x1b[0m"),
            "{row:?}"
        );
        assert!(
            row.ends_with("\x1b[0m\x1b[38;2;52;86;164m\u{e0b4}\x1b[0m"),
            "{row:?}"
        );
        // Any background other than the sections' own would paint a box behind the caps
        assert_eq!(row.matches("\x1b[48;").count(), 1, "{row:?}");
    }

    #[test]
    fn right_group_is_pushed_against_the_usable_width() {
        let row = |usable| {
            let left = vec![Section::new("Opus", GRAY, WHITE)];
            let right = vec![Section::new("$0.42", PURPLE, WHITE)];
            strip_ansi(&format_row_within(left, right, usable))
        };
        assert_eq!(row(Some(40)).width(), 40);
        assert!(row(Some(40)).contains("   "));

        // Too narrow, or width unknown: one continuous powerline, no padding
        let continuous = group_width(&[
            Section::new("Opus", GRAY, WHITE),
            Section::new("$0.42", PURPLE, WHITE),
        ]);
        assert_eq!(row(Some(10)).width(), continuous);
        assert_eq!(row(None).width(), continuous);
    }

    /// Narrows `sections` one cell at a time and checks that they drop out in `order`,
    /// only once the joined row no longer fits, and that what is left then fits.
    fn assert_drops_in_order(sections: impl Fn() -> (Vec<Section>, Vec<Section>), order: &[&str]) {
        let row = |usable| {
            let (left, right) = sections();
            strip_ansi(&format_row_within(left, right, Some(usable)))
        };
        let (left, right) = sections();
        let joined = group_width(&left.into_iter().chain(right).collect::<Vec<_>>());

        for usable in (1..=joined + 10).rev() {
            let row = row(usable);
            let dropped = order.iter().take_while(|text| !row.contains(*text)).count();
            assert!(
                order[dropped..].iter().all(|text| row.contains(text)),
                "{usable}: {row}"
            );
            if usable >= joined {
                assert_eq!(dropped, 0, "{usable}: {row}");
            } else {
                assert!(dropped > 0, "{usable}: {row}");
                if dropped < order.len() {
                    assert!(row.width() <= usable, "{usable}: {row}");
                }
            }
        }
    }

    #[test]
    fn a_narrow_session_row_drops_its_least_useful_sections_first() {
        let input = input(json!({
            "agent": { "name": "reviewer" },
            "cost": {
                "total_cost_usd": 0.42, "total_duration_ms": 754_000,
                "total_lines_added": 156, "total_lines_removed": 23,
            },
            "context_window": {
                "used_percentage": 37.2, "total_input_tokens": 74_500,
            },
            "prompt_cache": {
                "warm": true, "caching_observed": true, "ttl": "1h",
                "expires_at": NOW + 2_520, "hit_ratio": 0.91,
            },
            "rate_limits": {
                "five_hour": { "used_percentage": 23.5, "resets_at": NOW + 7_980 },
                "seven_day": { "used_percentage": 41.2, "resets_at": NOW + 277_200 },
                "spend_limit": { "used_percentage": 62.8, "resets_at": NOW + 12 * 86_400 },
            },
        }));
        assert_drops_in_order(
            || session_sections(&input, NOW),
            &[
                "+156/-23",
                "12m34s",
                "reviewer",
                "$0.42",
                "7d 41%",
                "cache 91%",
                "spend 63%",
                "5h 24%",
                "37% 74k",
            ],
        );
    }

    #[test]
    fn a_narrow_location_row_keeps_the_directory_longest() {
        let input = input(json!({
            "session_name": "my-session",
            "worktree": { "name": "my-feature", "branch": "worktree-my-feature", "original_branch": "master" },
            "pr": { "number": 1234, "review_state": "approved" },
        }));
        assert_drops_in_order(
            || {
                let (left, mut right) = location_sections(&input);
                // As `run` adds it, from the config file
                right.push(
                    Section::new("\u{f007} me@work.com", PURPLE, WHITE).priority(priority::ACCOUNT),
                );
                (left, right)
            },
            &[
                "my-session",
                "me@work.com",
                "\u{29c9} my-feature",
                "PR #1234",
                "\u{e0a0} worktree-my-feature",
            ],
        );
        // The directory is all that is left
        let (left, right) = location_sections(&input);
        assert_eq!(
            strip_ansi(&format_row_within(left, right, Some(1))),
            strip_ansi(&format_sections(&[Section::new("demo", BLUE, WHITE)]))
        );
    }

    #[test]
    fn compact_formatters() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(74_500), "74k");
        assert_eq!(fmt_tokens(1_250_000), "1.2M");

        assert_eq!(fmt_duration_secs(45), "45s");
        assert_eq!(fmt_duration_secs(754), "12m34s");
        assert_eq!(fmt_duration_secs(7_980), "2h13m");
        assert_eq!(fmt_duration_secs(3 * 86_400 + 5 * 3_600), "3d5h");

        assert_eq!(fmt_cache_countdown(59), "59s");
        assert_eq!(fmt_cache_countdown(3_600), "60m");
    }

    #[test]
    fn usage_color_thresholds() {
        assert_eq!(usage_colors(59.0).0, GREEN);
        assert_eq!(usage_colors(59.5).0, YELLOW);
        assert_eq!(usage_colors(80.0).0, YELLOW);
        assert_eq!(usage_colors(80.5).0, RED);
    }
}
