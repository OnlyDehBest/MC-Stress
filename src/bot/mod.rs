mod inbound;
mod outbound;

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rand::Rng;
use tokio::net::TcpStream;
use tokio::time::{interval, Instant, MissedTickBehavior};

use crate::behaviour::Behaviour;
use crate::entities::EntityStore;
use crate::model::BotModel;
use crate::modules::{Modules, RosterGuard, Timer};
use crate::physics::Body;
use crate::protocol::{write_string, write_varint, Connection, Frame};
use crate::reconnect::Reconnect;
use crate::stats::CountGuard;
use crate::swarm::BotSwarm;
use crate::versions::ProtocolSpec;
use crate::world::{BlockTable, World};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const JOIN_TIMEOUT: Duration = Duration::from_secs(60);
const SILENCE_TIMEOUT: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(50);
const PROBE_POLL: Duration = Duration::from_millis(50);
const REJOIN_MILLIS: std::ops::Range<u64> = 3000..6000;

#[derive(Clone)]
pub struct BotConfig {
    pub host: String,
    pub port: u16,
    pub address: SocketAddr,
    pub spec: &'static ProtocolSpec,
    pub view_distance: i8,
    pub spread_seconds: f64,
    pub model: BotModel,
    pub chat_message: Option<String>,
    pub commands: Vec<String>,
    pub modules: Modules,
    pub attack_interval: Duration,
    pub mine_interval: Duration,
    pub swing: bool,
    pub mine: bool,
    pub attack: bool,
    pub interact: bool,
    pub action_interval: Duration,
    pub reconnect_delay: Option<Duration>,
}

pub enum Ending {
    Left,
    Kicked(String),
    Failed(String),
}

impl From<io::Error> for Ending {
    fn from(error: io::Error) -> Self {
        Ending::Failed(error.to_string())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Login,
    Configuration,
    Play,
}

struct Timers {
    action: Timer,
    attack: Timer,
    mine: Timer,
    build: Timer,
    throw: Timer,
}

impl Timers {
    fn new(config: &BotConfig) -> Self {
        Timers {
            action: Timer::new(config.action_interval),
            attack: Timer::new(config.attack_interval),
            mine: Timer::new(config.mine_interval),
            build: Timer::new(Duration::from_millis(config.modules.build_interval_ms)),
            throw: Timer::new(Duration::from_millis(config.modules.throw_interval_ms)),
        }
    }
}

struct Dig {
    target: (i32, i32, i32),
    face: u8,
    elapsed: u32,
}

#[derive(Default)]
struct Player {
    body: Body,
    yaw: f32,
    pitch: f32,
    entity_id: i32,
    spawned: bool,
    loaded_sent: bool,
    ticks_since_spawn: u32,
    sprinting: bool,
    input: u8,
    sent_position: (f64, f64, f64),
    sent_look: (f32, f32),
    sent_on_ground: bool,
    grounded: bool,
    ticks_since_position: u32,
    pending_teleports: Vec<Teleport>,
    flying: bool,
}

struct Teleport {
    id: i32,
    position: (f64, f64, f64),
    look: (f32, f32),
}

struct Session {
    id: u64,
    config: Arc<BotConfig>,
    swarm: Arc<BotSwarm>,
    connection: Connection,
    phase: Phase,
    compression_threshold: Option<i32>,
    player: Player,
    world: World,
    entities: EntityStore,
    behaviour: Behaviour,
    timers: Timers,
    username: String,
    command_index: usize,
    placed: Option<(i32, i32, i32)>,
    roster: Option<RosterGuard>,
    leave_at: Option<Instant>,
    last_server_tick: Option<Instant>,
    sequence: i32,
    dig: Option<Dig>,
    connected: Option<CountGuard>,
    joined_at: Option<Instant>,
    returning: bool,
    moving: Option<CountGuard>,
}

pub async fn run_bot(config: Arc<BotConfig>, id: u64, username: String, swarm: Arc<BotSwarm>) {
    let mut retry = config.reconnect_delay.map(Reconnect::new);
    let mut lost = false;
    loop {
        let (ending, joined_for) = match Session::open(config.clone(), id, swarm.clone()).await {
            Ok(mut session) => {
                session.returning = lost;
                let ending = session.run(&username).await;
                (ending, session.joined_at.map(|at| at.elapsed()))
            }
            Err(ending) => (ending, None),
        };
        swarm.stats.tps.release(id);
        swarm.stats.mspt.release(id);
        let pause = if matches!(ending, Ending::Left) {
            swarm.stats.rejoins.fetch_add(1, Ordering::Relaxed);
            Duration::from_millis(rand::thread_rng().gen_range(REJOIN_MILLIS))
        } else {
            swarm.report(&username, ending);
            if !std::mem::replace(&mut lost, true) {
                swarm.stats.lost_bots.fetch_add(1, Ordering::Relaxed);
            }
            let Some(retry) = retry.as_mut() else {
                return;
            };
            let Some(pause) = retry.next_pause(joined_for) else {
                swarm.log(format!("{username}: gave up reconnecting."));
                return;
            };
            pause
        };
        tokio::time::sleep(pause).await;
    }
}

pub async fn probe_join(config: Arc<BotConfig>, username: &str) -> Option<String> {
    let scratch = BotSwarm::new();
    let mut session = Session::open(config, 0, scratch.clone()).await.ok()?;
    let joined = async {
        while scratch.stats.connected.load(Ordering::Relaxed) == 0 {
            tokio::time::sleep(PROBE_POLL).await;
        }
    };
    tokio::select! {
        ending = session.run(username) => match ending {
            Ending::Kicked(reason) => Some(reason),
            Ending::Failed(_) | Ending::Left => None,
        },
        () = joined => None,
    }
}

impl Session {
    async fn open(config: Arc<BotConfig>, id: u64, swarm: Arc<BotSwarm>) -> Result<Self, Ending> {
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(config.address))
            .await
            .map_err(|_| Ending::Failed("connect timeout".into()))??;
        let profile = config.model.profile();
        let behaviour = Behaviour::new(&profile, config.spread_seconds);
        Ok(Session {
            id,
            connection: Connection::new(stream),
            phase: Phase::Login,
            player: Player::default(),
            world: World::new(BlockTable::for_spec(config.spec)),
            entities: EntityStore::default(),
            behaviour,
            timers: Timers::new(&config),
            username: String::new(),
            command_index: id as usize,
            placed: None,
            roster: None,
            leave_at: None,
            last_server_tick: None,
            sequence: 0,
            dig: None,
            compression_threshold: None,
            connected: None,
            joined_at: None,
            returning: false,
            moving: None,
            config,
            swarm,
        })
    }

    async fn run(&mut self, username: &str) -> Ending {
        match self.drive(username).await {
            Ok(never) => match never {},
            Err(ending) => ending,
        }
    }

    async fn drive(&mut self, username: &str) -> Result<std::convert::Infallible, Ending> {
        self.username = username.to_string();
        self.greet(username);
        self.connection.flush().await?;
        let started = Instant::now();
        let mut last_read = started;
        let mut ticker = interval(TICK);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                result = self.connection.fill() => {
                    result?;
                    last_read = Instant::now();
                    while let Some(frame) = self.connection.next_frame()? {
                        self.receive(frame)?;
                    }
                }
                _ = ticker.tick() => {
                    if last_read.elapsed() > SILENCE_TIMEOUT {
                        return Err(Ending::Failed("server stopped responding".into()));
                    }
                    if self.connected.is_none() && started.elapsed() > JOIN_TIMEOUT {
                        return Err(Ending::Failed("join timeout".into()));
                    }
                    if self.leave_at.is_some_and(|at| Instant::now() >= at) {
                        return Err(Ending::Left);
                    }
                    if self.phase == Phase::Play {
                        self.tick();
                    }
                }
            }
            if let Err(error) = self.connection.flush().await {
                self.drain()?;
                return Err(error.into());
            }
        }
    }

    fn drain(&mut self) -> Result<(), Ending> {
        while let Some(frame) = self.connection.next_frame()? {
            self.receive(frame)?;
        }
        Ok(())
    }

    fn greet(&mut self, username: &str) {
        let mut handshake = Vec::new();
        write_varint(&mut handshake, self.config.spec.protocol);
        write_string(&mut handshake, &self.config.host);
        handshake.extend_from_slice(&self.config.port.to_be_bytes());
        write_varint(&mut handshake, 2);
        self.connection.send(0x00, &handshake);

        let mut start = Vec::new();
        write_string(&mut start, username);
        start.extend_from_slice(&rand::thread_rng().gen::<[u8; 16]>());
        self.connection.send(0x00, &start);
    }

    fn receive(&mut self, frame: Frame) -> Result<(), Ending> {
        match self.phase {
            Phase::Login => self.receive_login(frame),
            Phase::Configuration => self.receive_configuration(frame),
            Phase::Play => self.receive_play(frame),
        }
    }
}
