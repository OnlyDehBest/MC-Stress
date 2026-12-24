pub const WALK_PER_TICK: f64 = 4.317 / 20.0;
pub const SPRINT_PER_TICK: f64 = 5.612 / 20.0;
pub const FLY_PER_TICK: f64 = 1.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Travel {
    Hold,
    Jitter,
    Wander,
    Roam,
    Explore,
}

#[derive(Clone, Copy)]
pub enum BotModel {
    Idle,
    Sentry,
    Spread,
    Wanderer,
    Movement,
    Runner,
    Voyager,
}

pub struct MovementProfile {
    pub disperse_scale: f64,
    pub travel: Travel,
}

impl BotModel {
    pub fn parse(value: &str) -> BotModel {
        match value {
            "idle" => BotModel::Idle,
            "spread" => BotModel::Spread,
            "wanderer" => BotModel::Wanderer,
            "movement" => BotModel::Movement,
            "runner" => BotModel::Runner,
            "voyager" => BotModel::Voyager,
            _ => BotModel::Sentry,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            BotModel::Idle => "idle",
            BotModel::Sentry => "sentry",
            BotModel::Spread => "spread",
            BotModel::Wanderer => "wanderer",
            BotModel::Movement => "movement",
            BotModel::Runner => "runner",
            BotModel::Voyager => "voyager",
        }
    }

    pub fn profile(&self) -> MovementProfile {
        let (disperse_scale, travel) = match self {
            BotModel::Idle => (0.0, Travel::Hold),
            BotModel::Sentry => (1.0, Travel::Hold),
            BotModel::Spread => (4.0, Travel::Hold),
            BotModel::Wanderer => (1.0, Travel::Wander),
            BotModel::Movement => (0.0, Travel::Jitter),
            BotModel::Runner => (1.0, Travel::Roam),
            BotModel::Voyager => (1.0, Travel::Explore),
        };
        MovementProfile {
            disperse_scale,
            travel,
        }
    }
}
