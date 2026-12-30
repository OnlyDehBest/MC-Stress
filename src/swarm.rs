use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tokio::sync::{broadcast, oneshot, Mutex};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{interval, MissedTickBehavior};

use crate::bot::{probe_join, run_bot, BotConfig, Ending};
use crate::breaking::BreakingPoint;
use crate::model::BotModel;
use crate::modules::{Conductor, Modules, LEADER};
use crate::stats::Stats;
use crate::versions::{self, ProtocolSpec};
use crate::world::ChunkCache;
use crate::{slp, text};

const MAX_REASONS: usize = 20;
const MAX_NAME: usize = 16;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartRequest {
    pub host: String,
    pub port: u16,
    pub protocol: Option<i32>,
    pub nickname: String,
    pub target: usize,
    pub step: usize,
    pub interval_ms: u64,
    pub view_distance: i8,
    pub spread_seconds: f64,
    pub mode: String,
    pub chat_message: Option<String>,
    pub command: Option<String>,
    pub swing: bool,
    pub mine: bool,
    pub attack: bool,
    pub interact: bool,
    pub action_interval_ms: u64,
    pub attack_interval_ms: u64,
    pub mine_interval_ms: u64,
    pub modules: Modules,
    pub reconnect: bool,
    pub reconnect_delay_seconds: u64,
}

impl Default for StartRequest {
    fn default() -> Self {
        StartRequest {
            host: "localhost".into(),
            port: 25565,
            protocol: None,
            nickname: "Bot".into(),
            target: 20,
            step: 5,
            interval_ms: 3000,
            view_distance: 8,
            spread_seconds: 6.0,
            mode: "sentry".into(),
            chat_message: None,
            command: None,
            swing: false,
            mine: false,
            attack: false,
            interact: false,
            action_interval_ms: 5000,
            attack_interval_ms: 0,
            mine_interval_ms: 0,
            modules: Modules::default(),
            reconnect: true,
            reconnect_delay_seconds: 5,
        }
    }
}

struct Run {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    endpoint: (SocketAddr, String),
    version: String,
    reports_tick_times: bool,
    needs_operator: bool,
}

struct Ramp {
    target: usize,
    nickname: String,
    spacing: Duration,
}

pub struct BotSwarm {
    pub stats: Stats,
    pub chunk_cache: ChunkCache,
    pub conductor: Conductor,
    running: AtomicBool,
    dispatched: AtomicUsize,
    target: AtomicUsize,
    run: Mutex<Option<Run>>,
    breaking_point: Mutex<BreakingPoint>,
    reasons: std::sync::Mutex<HashMap<String, usize>>,
    broadcaster: broadcast::Sender<String>,
}

fn cleaned(value: Option<&str>, strip_slash: bool) -> Option<String> {
    let mut text = value?.trim();
    if strip_slash {
        text = text.trim_start_matches('/');
    }
    (!text.is_empty()).then(|| text.to_string())
}

fn command_list(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(';')
        .filter_map(|command| cleaned(Some(command), true))
        .collect()
}

fn bot_name(prefix: &str, number: usize) -> String {
    let suffix = format!("_{number}");
    let room = MAX_NAME.saturating_sub(suffix.len());
    let head: String = prefix.chars().take(room).collect();
    format!("{head}{suffix}")
}

impl BotSwarm {
    pub fn new() -> Arc<Self> {
        let (broadcaster, _) = broadcast::channel(256);
        Arc::new(BotSwarm {
            stats: Stats::default(),
            chunk_cache: ChunkCache::default(),
            conductor: Conductor::default(),
            running: AtomicBool::new(false),
            dispatched: AtomicUsize::new(0),
            target: AtomicUsize::new(0),
            run: Mutex::new(None),
            breaking_point: Mutex::new(BreakingPoint::default()),
            reasons: Default::default(),
            broadcaster,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.broadcaster.subscribe()
    }

    fn broadcast(&self, message: String) {
        let _ = self.broadcaster.send(message);
    }

    pub fn log(&self, line: String) {
        let line = format!("[{}] {line}", clock());
        self.broadcast(serde_json::json!({ "type": "log", "line": line }).to_string());
    }

    pub fn report(&self, username: &str, ending: Ending) {
        let (counter, reason) = match ending {
            Ending::Left => return,
            Ending::Kicked(reason) => (
                &self.stats.kicks,
                format!("kicked: {}", text::plain(&reason)),
            ),
            Ending::Failed(reason) => (&self.stats.errors, reason),
        };
        counter.fetch_add(1, Ordering::Relaxed);
        let first = {
            let mut reasons = self.reasons();
            let known = reasons.len();
            let count = reasons.entry(reason.clone()).or_insert(0);
            *count += 1;
            *count == 1 && known < MAX_REASONS
        };
        if first {
            self.log(format!("{username}: {reason}"));
            let lower = reason.to_ascii_lowercase();
            if lower.contains("throttl") {
                self.log("Hint: set connection-throttle to -1 (bukkit.yml, or paper-global.yml on 26.4+), or raise the interval.".into());
            }
            if lower.contains("spam") {
                self.log("Hint: the server anti-spam kicks bots that chat too often: raise the action interval.".into());
            }
            if lower.contains("too fast") {
                self.log(
                    "Hint: set login-ratelimit to 0 in velocity.toml, or raise the interval."
                        .into(),
                );
            }
        }
    }

    fn reasons(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.reasons
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub async fn start(self: &Arc<Self>, request: StartRequest) -> Result<(), String> {
        let mut run = self.run.lock().await;
        if run.is_some() {
            return Err("A test is already running. Press Stop before starting again.".into());
        }

        let host = request.host.trim().to_string();
        let address = slp::reachable_address((host.as_str(), request.port))
            .await
            .map_err(|error| format!("Server not reachable: {error}"))?;
        let spec = self.resolve_spec(&request, address, &host).await?;

        let nickname: String = request
            .nickname
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let nickname = if nickname.is_empty() {
            "Bot".to_string()
        } else {
            nickname
        };
        let target = request.target.clamp(1, 10_000);
        let step = request.step.max(1);
        let interval_ms = request.interval_ms.max(250);
        let model = BotModel::parse(&request.mode);
        let action_interval = Duration::from_millis(request.action_interval_ms.max(500));
        let own_interval = |millis: u64| {
            if millis == 0 {
                action_interval
            } else {
                Duration::from_millis(millis.max(250))
            }
        };
        let mut config = BotConfig {
            host: host.clone(),
            port: request.port,
            address,
            spec,
            view_distance: request.view_distance.clamp(2, 32),
            spread_seconds: request.spread_seconds.clamp(0.0, 600.0),
            model,
            chat_message: cleaned(request.chat_message.as_deref(), false),
            commands: command_list(request.command.as_deref()),
            modules: request.modules.normalized(),
            attack_interval: own_interval(request.attack_interval_ms),
            mine_interval: own_interval(request.mine_interval_ms),
            swing: request.swing,
            mine: request.mine,
            attack: request.attack,
            interact: request.interact,
            action_interval,
            reconnect_delay: request
                .reconnect
                .then(|| Duration::from_secs(request.reconnect_delay_seconds.clamp(1, 300))),
        };
        if request.protocol.is_none() {
            config.spec = self.confirm_spec(&config, &nickname).await;
        }
        let spec = config.spec;
        let config = Arc::new(config);

        let leader = bot_name(&nickname, LEADER as usize);
        let actions: Vec<&str> = [
            (config.chat_message.is_some(), "chat"),
            (!config.commands.is_empty(), "command"),
            (config.swing, "swing"),
            (config.mine, "mine"),
            (config.attack, "attack"),
            (config.interact, "interact"),
            (config.reconnect_delay.is_some(), "reconnect"),
        ]
        .iter()
        .filter_map(|(enabled, name)| enabled.then_some(*name))
        .chain(config.modules.labels())
        .collect();
        let actions = if actions.is_empty() {
            "none".to_string()
        } else {
            actions.join("+")
        };

        self.stats.reset();
        self.conductor.reset();
        self.reasons().clear();
        self.dispatched.store(0, Ordering::Relaxed);
        self.target.store(target, Ordering::Relaxed);
        *self.breaking_point.lock().await = BreakingPoint::default();

        self.log(format!(
            "Start: {target} bots on {host}:{} · nick {nickname} · {} (proto {}) · {step} bots every {interval_ms}ms · view {} chunks · spread {}s · model {} · actions {actions}",
            config.port,
            spec.name,
            spec.protocol,
            config.view_distance,
            config.spread_seconds,
            model.label()
        ));

        let needs_operator = config.modules.needs_operator();
        if needs_operator {
            self.log(format!(
                "These modules need operator rights: run `op {leader}` on the server."
            ));
        }

        let ramp = Ramp {
            target,
            nickname,
            spacing: Duration::from_micros(interval_ms * 1000 / step as u64)
                .max(Duration::from_millis(1)),
        };
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(self.clone().drive(config, ramp, stopped));
        *run = Some(Run {
            stop,
            task,
            endpoint: (address, host),
            version: format!("{} ({})", spec.name, spec.protocol),
            reports_tick_times: spec.play_in.debug_sample >= 0,
            needs_operator,
        });
        self.running.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn drive(
        self: Arc<Self>,
        config: Arc<BotConfig>,
        ramp: Ramp,
        mut stopped: oneshot::Receiver<()>,
    ) {
        let mut bots = JoinSet::new();
        let mut ticker = interval(ramp.spacing);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut spawned = 0;
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                _ = ticker.tick(), if spawned < ramp.target => {
                    spawned += 1;
                    self.dispatched.store(spawned, Ordering::Relaxed);
                    let username = bot_name(&ramp.nickname, spawned);
                    bots.spawn(run_bot(config.clone(), spawned as u64, username, self.clone()));
                    if spawned == ramp.target {
                        self.log(format!("Ramp complete: {spawned} bots dispatched."));
                    }
                }
                Some(_) = bots.join_next() => {}
            }
        }
        bots.shutdown().await;
    }

    async fn resolve_spec(
        &self,
        request: &StartRequest,
        address: SocketAddr,
        host: &str,
    ) -> Result<&'static ProtocolSpec, String> {
        if let Some(protocol) = request.protocol {
            return versions::spec_for(protocol).ok_or_else(|| {
                format!(
                    "Protocol {protocol} is not supported. Supported: {}",
                    versions::supported_list()
                )
            });
        }
        let status = slp::ping(address, host, versions::PING_PROTOCOL)
            .await
            .map_err(|error| format!("Version detection failed: {error}"))?;
        let name = status.version_name.unwrap_or_else(|| "?".into());
        let protocol = status
            .protocol
            .ok_or_else(|| "The server did not report a protocol: set it manually.".to_string())?;
        if let Some(spec) = versions::spec_for(protocol) {
            self.log(format!("Detected version: {name} (protocol {protocol})."));
            return Ok(spec);
        }
        let spec = versions::closest_spec(protocol).ok_or_else(|| {
            format!("The server hides its protocol ({name} reports {protocol}): use manual protocol mode.")
        })?;
        self.log(format!(
            "Protocol {protocol} ({name}) is not in the table: using {} ({}). It works only if the server accepts that client version (ViaVersion/ViaBackwards).",
            spec.name, spec.protocol
        ));
        Ok(spec)
    }

    async fn confirm_spec(&self, config: &BotConfig, nickname: &str) -> &'static ProtocolSpec {
        let oldest = versions::oldest().protocol;
        let echoes_client = slp::ping(config.address, &config.host, oldest)
            .await
            .is_ok_and(|status| status.protocol == Some(oldest));
        if !echoes_client || config.spec.protocol == oldest {
            return config.spec;
        }
        self.log("The server answers for several versions: checking with a test join.".into());
        let kick = probe_join(Arc::new(config.clone()), &bot_name(nickname, 0)).await;
        let Some(spec) = kick.as_deref().and_then(versions::named_in) else {
            return config.spec;
        };
        self.log(format!(
            "The server behind it runs {}: using protocol {}.",
            spec.name, spec.protocol
        ));
        spec
    }

    pub async fn stop(&self) {
        let Some(run) = self.run.lock().await.take() else {
            return;
        };
        self.running.store(false, Ordering::SeqCst);
        let connected = self.stats.connected.load(Ordering::Relaxed);
        let _ = run.stop.send(());
        let _ = run.task.await;
        self.chunk_cache.clear();
        self.dispatched.store(0, Ordering::Relaxed);
        self.target.store(0, Ordering::Relaxed);
        self.log(format!("Stop: {connected} bots disconnected."));
        let mut reasons: Vec<(String, usize)> = self.reasons().clone().into_iter().collect();
        reasons.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        for (reason, count) in reasons.into_iter().take(5) {
            self.log(format!("{count}× {reason}"));
        }
    }

    pub async fn endpoint(&self) -> Option<(SocketAddr, String)> {
        self.run
            .lock()
            .await
            .as_ref()
            .map(|run| run.endpoint.clone())
    }

    pub async fn publish(&self, status: Option<slp::ServerStatus>) {
        let stats = &self.stats;
        let connected = stats.connected.load(Ordering::Relaxed);
        let lost = stats.lost_bots.load(Ordering::Relaxed);
        let errors = stats.errors.load(Ordering::Relaxed);
        let kicks = stats.kicks.load(Ordering::Relaxed);
        let running = self.running.load(Ordering::SeqCst);
        let tps = stats.tps.current().filter(|_| running && connected > 0);
        let latency = status.as_ref().map(|status| status.latency_ms);

        let breaking_point = {
            let mut point = self.breaking_point.lock().await;
            if running {
                let dispatched = self.dispatched.load(Ordering::Relaxed);
                if let Some(message) = point.observe(connected, dispatched, lost, tps, latency) {
                    self.log(message);
                }
            }
            point.at_bots
        };
        let (version, reports_tick_times, needs_operator) = match self.run.lock().await.as_ref() {
            Some(run) => (
                Some(run.version.clone()),
                Some(run.reports_tick_times),
                run.needs_operator,
            ),
            None => (None, None, false),
        };
        let operator = needs_operator.then(|| self.conductor.operator());
        let mspt = stats.mspt.current().filter(|_| running && connected > 0);
        let server = status.map(|status| {
            serde_json::json!({ "latency": status.latency_ms, "online": status.online, "max": status.max, "name": status.version_name })
        });
        self.broadcast(
            serde_json::json!({
                "type": "stats",
                "stats": {
                    "alive": connected,
                    "target": self.target.load(Ordering::Relaxed),
                    "moving": stats.moving.load(Ordering::Relaxed),
                    "errors": errors,
                    "kicks": kicks,
                    "chunks": stats.chunks.load(Ordering::Relaxed),
                    "corrections": stats.corrections.load(Ordering::Relaxed),
                    "rejoins": stats.rejoins.load(Ordering::Relaxed),
                    "reconnects": stats.reconnects.load(Ordering::Relaxed),
                    "operator": operator,
                    "tps": tps,
                    "mspt": mspt.map(|mspt| mspt.average),
                    "msptMax": mspt.map(|mspt| mspt.max),
                    "msptAvailable": reports_tick_times,
                    "breakingPoint": breaking_point,
                    "running": running,
                    "version": version,
                    "server": server,
                }
            })
            .to_string(),
        );
    }
}

fn clock() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    format!(
        "{:02}:{:02}:{:02} UTC",
        (seconds / 3600) % 24,
        (seconds / 60) % 60,
        seconds % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_exceed_the_protocol_limit() {
        assert_eq!(bot_name("Bot", 7), "Bot_7");
        assert_eq!(bot_name("AVeryLongNickname", 120), "AVeryLongNic_120");
        assert_eq!(bot_name("AVeryLongNickname", 120).len(), 16);
    }

    #[test]
    fn several_commands_are_split_on_semicolons() {
        assert_eq!(command_list(Some("/spawn; home ;;")), ["spawn", "home"]);
        assert!(command_list(None).is_empty());
    }

    #[test]
    fn commands_lose_the_leading_slash() {
        assert_eq!(cleaned(Some(" /spawn "), true).as_deref(), Some("spawn"));
        assert_eq!(cleaned(Some("   "), false), None);
    }
}
