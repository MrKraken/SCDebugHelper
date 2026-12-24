//! Line parser: recognises the few log tags that describe gameplay and extracts their fields.

use crate::time::parse_timestamp;
use serde_json::json;

/// Event kinds, as stored in the database.
pub mod kind {
    /// An actor (player, NPC or creature) died: `subject` victim, `target` killer, `item` weapon class, `state` damage type.
    pub const KILL: &str = "kill";
    /// A vehicle advanced a destroy level: `subject` vehicle, `target` cause, `state` how (`Collision`, `SelfDestruct`, ...).
    pub const VEHICLE_DESTROYED: &str = "vehicle_destroyed";
    /// A mission objective changed state: `ref_id` mission, `item` objective, `state` its new state.
    pub const MISSION_OBJECTIVE: &str = "mission_objective";
    /// A mission ended: `ref_id` mission, `state` `completed`, `failed`, ...
    pub const MISSION_END: &str = "mission_end";
    /// How the mission ended for the player: `state` completion type, `item` reason, `target` player.
    pub const MISSION_RESULT: &str = "mission_result";
    /// A player left a mission: `ref_id` mission, `target` the player's id. Logged when abandoning, when kicked, and
    /// (with no result line) when logging out drops the mission.
    pub const MISSION_LEFT: &str = "mission_left";
    /// A contract was accepted: `subject` title, `ref_id` mission; the reputation reward is in `detail`.
    pub const CONTRACT_ACCEPTED: &str = "contract_accepted";
    /// A new objective notification: `subject` the text, `ref_id` mission, `item` objective.
    pub const OBJECTIVE_NEW: &str = "objective_new";
    /// Entering or leaving a zone (armistice, jurisdiction, private property): `state` `entered` or `left`.
    pub const ZONE_CHANGE: &str = "zone_change";
    /// An insurance claim was requested: `subject` the entitlement URN.
    pub const INSURANCE_CLAIM: &str = "insurance_claim";
    /// An item was equipped: `item` class, `subject` port.
    pub const EQUIP: &str = "equip";
    /// An item was attached to one of the player's slots (worn, holstered, held): `item` class, `subject` slot, `ref_id`
    /// item id, `target` player. The whole kit is attached again each time the character loads, body first.
    pub const ATTACHED: &str = "attached";
    /// An item was stored: `item` class, `target` who stored it.
    pub const STORE: &str = "store";
    /// A quantum drive arrived: `subject` vehicle, `state` what the log called the arrival.
    pub const QT_ARRIVED: &str = "qt_arrived";
    /// A vehicle hit the ocean boundary: `state` `countdown` or `destroyed`.
    pub const BOUNDARY_VIOLATION: &str = "boundary_violation";
    /// The log header: `subject` build, `state` environment, `ref_id` session.
    pub const SESSION_START: &str = "session_start";
    /// A character on the account: `subject` name, `ref_id` GEID, `state` `current` for the one in use.
    pub const LOGIN_CHARACTER: &str = "login_character";
    /// The client disconnected from the game server: `state` reason, `subject` nickname.
    pub const DISCONNECT: &str = "disconnect";
    /// The server dropped the player's connection: `state` `logout` (the player asked to leave), `kicked_inactive`
    /// (idle too long) or the raw reason; `ref_id` session. A logout ends every open mission without a log line.
    pub const SERVER_LEFT: &str = "server_left";
    /// The client finished loading a game mode: `state` `pu` (the persistent universe), `menu` (the front end) or the
    /// game rules in lower case; `ref_id` the client session.
    pub const GAME_MODE: &str = "game_mode";
    /// The game quit cleanly: `state` `console` (quit from the menu), `user_closed` (window closed) or the raw reason.
    /// A log that ends without one crashed.
    pub const QUIT: &str = "quit";
    /// A shop purchase request: `subject` shop, `item` item, `ref_id` shop id; `detail` has `price` (the total in the
    /// currency) and `quantity`. The balance drops by `price` a fraction of a second later.
    pub const SHOP_BUY: &str = "shop_buy";
    /// A shop sale request, same fields as [`SHOP_BUY`].
    pub const SHOP_SELL: &str = "shop_sell";
    /// A commodity sale: `subject` shop; `detail` has `price` (the amount) and `quantity`.
    pub const COMMODITY_SELL: &str = "commodity_sell";
    /// A rental request, same fields as [`SHOP_BUY`].
    pub const SHOP_RENTAL: &str = "shop_rental";
    /// A refinery request: `subject` shop; no amount.
    pub const SHOP_REFINERY: &str = "shop_refinery";
    /// An insurance claim sent to the server: `ref_id` claim id, `subject` entitlement; `detail` has `expedited`.
    pub const CLAIM_REQUEST: &str = "claim_request";
    /// The server's answer to a claim: `ref_id` claim id, `state` the result (`success`, ...).
    pub const CLAIM_RESULT: &str = "claim_result";
    /// A refuel request notice: `state` `accepted` or `complete`.
    pub const REFUEL_REQUEST: &str = "refuel_request";
    /// A blueprint was awarded: `subject` the blueprint name. The notification's mission id is always nil, so no `ref_id`.
    pub const BLUEPRINT_RECEIVED: &str = "blueprint_received";
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LogEvent {
    pub at_ms: i64,
    pub kind: &'static str,
    pub subject: Option<String>,
    pub target: Option<String>,
    pub item: Option<String>,
    pub zone: Option<String>,
    pub state: Option<String>,
    /// A mission, session or entity id.
    pub ref_id: Option<String>,
    /// Extra fields as a JSON object.
    pub detail: Option<String>,
    /// Identifies the source line, so reading the same line twice does not record it twice.
    pub line_hash: i64,
}

fn line_hash(line: &str) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in line.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h as i64
}

/// Returns the text between `start` and `end` after the first `start`, and moves `s` past `end`.
fn take<'a>(s: &mut &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = s.find(start)? + start.len();
    let rest = &s[from..];
    let to = rest.find(end)?;
    *s = &rest[to + end.len()..];
    Some(&rest[..to])
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// `unknown` and empty names are "nobody".
fn known(name: &str) -> Option<String> {
    non_empty(name).filter(|n| !n.eq_ignore_ascii_case("unknown"))
}

/// Entity names end in `_<entity id>`; players have plain handles. Returns the name without the id and whether it was an entity.
fn entity(name: &str, id: &str) -> (String, bool) {
    match name.strip_suffix(&format!("_{id}")) {
        Some(base) if !base.is_empty() && id != "0" => (base.to_string(), true),
        _ => (name.to_string(), false),
    }
}

fn actor_kind(is_entity: bool, name: &str) -> &'static str {
    if !is_entity {
        return "player";
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("human") || lower.starts_with("npc") || lower.starts_with("pu_") { "npc" } else { "creature" }
}

/// `MISSION_OBJECTIVE_STATE_INPROGRESS` with prefix `MISSION_OBJECTIVE_STATE_` becomes `inprogress`.
fn short_state(value: &str, prefix: &str) -> String {
    value.strip_prefix(prefix).unwrap_or(value).to_ascii_lowercase()
}

/// A nil GUID means "no mission/objective".
fn guid(value: &str) -> Option<String> {
    non_empty(value).filter(|v| v.chars().any(|c| c != '0' && c != '-'))
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Header lines the game writes before the startup arguments. They are folded into one `session_start` event.
const HEADER_PREFIXES: [&str; 9] = [
    "Built on", "Running", "Executable:", "FileVersion:", "ProductVersion:", "Using ", "Host CPU:", "Logical CPU", "[Trace]",
];

struct Header {
    at_ms: i64,
    hash: i64,
    file_version: Option<String>,
    built_on: Option<String>,
    environment: Option<String>,
    session: Option<String>,
    env_session: Option<String>,
    host_session: Option<String>,
}

impl Header {
    fn field(rest: &str, name: &str) -> Option<String> {
        let value = rest.split_once(name)?.1;
        non_empty(value.trim().trim_matches('\''))
    }

    fn take_line(&mut self, rest: &str) {
        if rest.starts_with("Built on") {
            self.built_on = non_empty(&rest["Built on".len()..]);
        } else if rest.starts_with("FileVersion:") {
            self.file_version = Header::field(rest, "FileVersion:");
        } else if rest.starts_with("[Trace] Environment:") {
            self.environment = Header::field(rest, "Environment:");
        } else if rest.starts_with("[Trace] @session:") {
            self.session = Header::field(rest, "@session:");
        } else if rest.starts_with("[Trace] @env_session:") {
            self.env_session = Header::field(rest, "@env_session:");
        } else if rest.starts_with("[Trace] @host_session:") {
            self.host_session = Header::field(rest, "@host_session:");
        }
    }

    fn into_event(self) -> LogEvent {
        LogEvent {
            at_ms: self.at_ms,
            kind: kind::SESSION_START,
            subject: self.file_version,
            state: self.environment,
            ref_id: self.session,
            detail: Some(
                json!({ "env_session": self.env_session, "host_session": self.host_session, "built_on": self.built_on })
                    .to_string(),
            ),
            line_hash: self.hash,
            ..Default::default()
        }
    }
}

/// Parses lines in order. Stateful only for the log header, which spans several lines.
#[derive(Default)]
pub struct LogParser {
    header: Option<Header>,
}

impl LogParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Events for one line; usually none.
    pub fn parse_line(&mut self, line: &str) -> Vec<LogEvent> {
        let Some((at, rest)) = parse_timestamp(line) else { return Vec::new() };
        let mut out = Vec::new();

        if rest.starts_with("Log started on") {
            out.extend(self.header.take().map(Header::into_event));
            self.header = Some(Header {
                at_ms: at,
                hash: line_hash(line),
                file_version: None,
                built_on: None,
                environment: None,
                session: None,
                env_session: None,
                host_session: None,
            });
            return out;
        }
        if let Some(header) = &mut self.header {
            if HEADER_PREFIXES.iter().any(|p| rest.starts_with(p)) {
                header.take_line(rest);
                return out;
            }
            out.extend(self.header.take().map(Header::into_event));
        }

        let Some(rest) = rest.strip_prefix('[') else { return out };
        let Some((_level, rest)) = rest.split_once("] <") else { return out };
        let Some((tag, body)) = rest.split_once('>') else { return out };
        let body = body.trim_start();

        let event = match tag {
            "Actor Death" => kill(body),
            "Vehicle Destruction" => vehicle_destroyed(body),
            "ObjectiveUpserted" => objective_upserted(body),
            "MissionEnded" => mission_ended(body),
            "EndMission" => mission_result(body),
            "PlayerLeft" => mission_left(body),
            "SHUDEvent_OnNotification" => notification(body),
            "CWallet::ProcessClaimToNextStep" => insurance_claim(body),
            "EquipItem" => equip(body),
            "AttachmentReceived" => attached(body),
            "StoreItem" => store(body),
            "Boundary Violation" => boundary_violation(body),
            "AccountLoginCharacterStatus_Character" => login_character(body),
            "Channel Disconnected" => disconnect(body).or_else(|| server_left(body)),
            "Context Establisher Done" => game_mode(body),
            "SystemQuit" => quit(body),
            "Claim request sent" => claim_request(body),
            "RmTokenResponseClaim" => claim_result(body),
            t if t.ends_with("::SendStandardItemBuyRequest") || t.ends_with("::SendShopBuyRequest") => {
                shop_request(kind::SHOP_BUY, body)
            }
            t if t.ends_with("::SendShopSellRequest") => shop_request(kind::SHOP_SELL, body),
            t if t.ends_with("::SendRentalRequest") => shop_request(kind::SHOP_RENTAL, body),
            t if t.ends_with("::SendCommoditySellRequest") => shop_request(kind::COMMODITY_SELL, body),
            t if t.ends_with("::OnRefineryRequest") => shop_request(kind::SHOP_REFINERY, body),
            t if t.starts_with("Quantum Drive Arrived") => qt_arrived(t, body),
            _ => None,
        };
        out.extend(event.map(|mut e| {
            e.at_ms = at;
            e.line_hash = line_hash(line);
            e
        }));
        out
    }
}

fn kill(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let victim = take(&mut s, "Kill: '", "'")?;
    let victim_id = take(&mut s, "[", "]")?;
    let zone = take(&mut s, "in zone '", "'");
    let killer = take(&mut s, "killed by '", "'")?;
    let killer_id = take(&mut s, "[", "]")?;
    let weapon = take(&mut s, "using '", "'")?;
    let weapon_class = take(&mut s, "[Class ", "]");
    let damage = take(&mut s, "damage type '", "'");
    let direction = (|| {
        let x = take(&mut s, "direction x: ", ",")?.parse::<f64>().ok()?;
        let y = take(&mut s, "y: ", ",")?.parse::<f64>().ok()?;
        let z = take(&mut s, "z: ", " ")?.parse::<f64>().ok()?;
        Some([x, y, z])
    })();

    let (victim_name, victim_entity) = entity(victim, victim_id);
    let (killer_name, killer_entity) = entity(killer, killer_id);
    let weapon = weapon_class.and_then(known).or_else(|| known(weapon));
    Some(LogEvent {
        kind: kind::KILL,
        subject: Some(victim_name.clone()),
        target: known(&killer_name),
        item: weapon,
        zone: zone.and_then(known),
        state: damage.and_then(non_empty),
        ref_id: Some(victim_id.to_string()),
        detail: Some(
            json!({
                "victim_kind": actor_kind(victim_entity, &victim_name),
                "killer_kind": actor_kind(killer_entity, &killer_name),
                "self_inflicted": victim_name == killer_name,
                "killer_id": killer_id,
                "direction": direction,
            })
            .to_string(),
        ),
        ..Default::default()
    })
}

fn vehicle_destroyed(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let vehicle = take(&mut s, "Vehicle '", "'")?;
    let vehicle_id = take(&mut s, "[", "]")?;
    let zone = take(&mut s, "in zone '", "'");
    let position = (|| {
        let x = take(&mut s, "pos x: ", ",")?.parse::<f64>().ok()?;
        let y = take(&mut s, "y: ", ",")?.parse::<f64>().ok()?;
        let z = take(&mut s, "z: ", " ")?.parse::<f64>().ok()?;
        Some([x, y, z])
    })();
    let driver = take(&mut s, "driven by '", "'");
    let from = take(&mut s, "from destroy level ", " ").and_then(|v| v.parse::<u32>().ok());
    let to = take(&mut s, "to ", " ").and_then(|v| v.parse::<u32>().ok());
    let causer = take(&mut s, "caused by '", "'");
    let causer_id = take(&mut s, "[", "]").unwrap_or("0");
    let cause = take(&mut s, "with '", "'");
    Some(LogEvent {
        kind: kind::VEHICLE_DESTROYED,
        subject: Some(entity(vehicle, vehicle_id).0),
        target: causer.and_then(|c| known(&entity(c, causer_id).0)),
        zone: zone.and_then(known),
        state: cause.and_then(non_empty),
        ref_id: Some(vehicle_id.to_string()),
        detail: Some(
            json!({ "from": from, "to": to, "driver": driver.and_then(known), "position": position }).to_string(),
        ),
        ..Default::default()
    })
}

fn objective_upserted(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let mission = take(&mut s, "mission_id ", " ")?;
    let objective = take(&mut s, "objective_id ", " ")?;
    let state = take(&mut s, "state ", " ")?;
    let created = take(&mut s, "created ", " ").map(|c| c == "1");
    let flags = take(&mut s, "flags=", " ");
    Some(LogEvent {
        kind: kind::MISSION_OBJECTIVE,
        ref_id: guid(mission),
        item: non_empty(objective),
        state: Some(short_state(state, "MISSION_OBJECTIVE_STATE_")),
        detail: Some(json!({ "created": created, "flags": flags }).to_string()),
        ..Default::default()
    })
}

fn mission_ended(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let mission = take(&mut s, "mission_id ", " ")?;
    let state = take(&mut s, "mission_state ", " ")?;
    Some(LogEvent {
        kind: kind::MISSION_END,
        ref_id: guid(mission),
        state: Some(short_state(state, "MISSION_STATE_")),
        ..Default::default()
    })
}

fn mission_result(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let mission = take(&mut s, "MissionId[", "]")?;
    let player = take(&mut s, "Player[", "]");
    let completion = take(&mut s, "CompletionType[", "]")?;
    let reason = take(&mut s, "Reason[", "]");
    Some(LogEvent {
        kind: kind::MISSION_RESULT,
        ref_id: guid(mission),
        target: player.and_then(non_empty),
        state: Some(completion.to_ascii_lowercase()),
        item: reason.and_then(non_empty),
        ..Default::default()
    })
}

/// `Received PlayerLeft push message for: mission_id X - player_id Y`
fn mission_left(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let mission = take(&mut s, "mission_id ", " ")?;
    let player = s.split_once("player_id ").map(|(_, p)| p.split_whitespace().next().unwrap_or(""));
    Some(LogEvent {
        kind: kind::MISSION_LEFT,
        ref_id: guid(mission),
        target: player.and_then(non_empty),
        ..Default::default()
    })
}

/// Notifications carry the interesting texts; the same text is logged again by `UpdateNotificationItem`, which is ignored.
fn notification(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let text = take(&mut s, "Added notification \"", "\" [")?;
    let mission = take(&mut s, "MissionId: [", "]").and_then(guid);
    let objective = take(&mut s, "ObjectiveId: [", "]").and_then(guid);
    let text = text.trim();

    if let Some(rest) = text.strip_prefix("Contract Accepted:") {
        let reputation = rest
            .split_once("<EM")
            .and_then(|(_, em)| em.split_once("Rep]"))
            .and_then(|(head, _)| head.rsplit_once('[')?.1.trim().parse::<i64>().ok());
        let blueprint = rest.contains("[BP]");
        let title = strip_tags(rest.split_once("<EM").map_or(rest, |(t, _)| t));
        return Some(LogEvent {
            kind: kind::CONTRACT_ACCEPTED,
            subject: non_empty(title.trim().trim_end_matches(':')),
            ref_id: mission,
            detail: Some(json!({ "reputation": reputation, "blueprint": blueprint }).to_string()),
            ..Default::default()
        });
    }
    if let Some(rest) = text.strip_prefix("Received Blueprint:") {
        return Some(LogEvent {
            kind: kind::BLUEPRINT_RECEIVED,
            subject: non_empty(rest.trim().trim_end_matches(':').trim()),
            ..Default::default()
        });
    }
    if let Some(rest) = text.strip_prefix("New Objective:") {
        return Some(LogEvent {
            kind: kind::OBJECTIVE_NEW,
            subject: non_empty(rest.trim().trim_end_matches(':')),
            ref_id: mission,
            item: objective,
            ..Default::default()
        });
    }

    if let Some(rest) = text.strip_prefix("Refuel Request ") {
        let state = rest.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
        return Some(LogEvent {
            kind: kind::REFUEL_REQUEST,
            state: non_empty(&state),
            ..Default::default()
        });
    }

    let (verb, rest) = text.split_once(' ')?;
    let state = match verb {
        "Entering" | "Entered" => "entered",
        "Leaving" | "Left" => "left",
        _ => return None,
    };
    if !["Armistice", "Jurisdiction", "Property", "Zone", "Restricted"].iter().any(|k| rest.contains(k)) {
        return None;
    }
    let (place, note) = match rest.split_once(" - ") {
        Some((place, note)) => (place, non_empty(note.trim_end_matches(':'))),
        None => (rest.trim_end_matches(':'), None),
    };
    Some(LogEvent {
        kind: kind::ZONE_CHANGE,
        subject: non_empty(place),
        state: Some(state.to_string()),
        detail: note.map(|n| json!({ "note": n }).to_string()),
        ..Default::default()
    })
}

/// The value of `name[...]` in a request line.
fn bracket<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let mut s = body;
    take(&mut s, &format!("{name}["), "]")
}

/// Shop, sale, rental, commodity and refinery requests: `... shopName[X] ... client_price[N] ... itemName[Y] quantity[Q]`.
fn shop_request(kind: &'static str, body: &str) -> Option<LogEvent> {
    let number = |name: &str| bracket(body, name).and_then(|v| v.parse::<f64>().ok());
    // Commodity sales state `amount`; the others `client_price`. Both are the total.
    let price = number("client_price").or_else(|| number("amount"));
    let item = bracket(body, "itemName").or_else(|| bracket(body, "resourceGUID"));
    let shop = bracket(body, "shopName")?;
    Some(LogEvent {
        kind,
        subject: non_empty(shop),
        item: item.and_then(non_empty),
        ref_id: bracket(body, "shopId").and_then(non_empty),
        state: bracket(body, "currencyType").and_then(non_empty),
        detail: Some(json!({ "price": price, "quantity": number("quantity") }).to_string()),
        ..Default::default()
    })
}

fn claim_request(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let id = take(&mut s, "claim request [", "]")?;
    let entitlement = take(&mut s, "entitlement [", "]");
    let expedited = take(&mut s, "Expedited: ", " ").map(|v| v == "1");
    Some(LogEvent {
        kind: kind::CLAIM_REQUEST,
        ref_id: non_empty(id),
        subject: entitlement.and_then(non_empty),
        detail: Some(json!({ "expedited": expedited }).to_string()),
        ..Default::default()
    })
}

fn claim_result(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let id = take(&mut s, "claim response [", "]")?;
    let result = take(&mut s, "result: ", " ");
    Some(LogEvent {
        kind: kind::CLAIM_RESULT,
        ref_id: non_empty(id),
        state: result.map(|r| r.trim_end_matches(',').to_ascii_lowercase()),
        ..Default::default()
    })
}

fn insurance_claim(body: &str) -> Option<LogEvent> {
    let mut s = body.strip_prefix("New Insurance Claim Request")?;
    let urn = take(&mut s, "entitlementURN: ", ",");
    let request = take(&mut s, "requestId : ", " ");
    Some(LogEvent {
        kind: kind::INSURANCE_CLAIM,
        subject: urn.and_then(non_empty),
        ref_id: request.and_then(non_empty),
        ..Default::default()
    })
}

fn equip(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let inventory = take(&mut s, "Inventory[", "]");
    let class = take(&mut s, "Class[", "]")?;
    let port = take(&mut s, "Port[", "]");
    Some(LogEvent {
        kind: kind::EQUIP,
        item: non_empty(class),
        subject: port.and_then(non_empty),
        ref_id: inventory.and_then(non_empty),
        ..Default::default()
    })
}

/// `Player[X] Attachment[<class>_<id>, <class>, <id>] Status[persistent] Port[Armor_Helmet] ...`. Only `persistent`
/// attachments count: `local` ones are the client's placeholder until the server answers.
fn attached(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let player = take(&mut s, "Player[", "]")?;
    let attachment = take(&mut s, "Attachment[", "]")?;
    let status = take(&mut s, "Status[", "]")?;
    let port = take(&mut s, "Port[", "]")?;
    if status != "persistent" {
        return None;
    }
    let mut parts = attachment.rsplit(", ");
    let (id, class) = (parts.next()?, parts.next()?);
    Some(LogEvent {
        kind: kind::ATTACHED,
        item: Some(non_empty(class)?),
        subject: Some(non_empty(port)?),
        ref_id: Some(non_empty(id)?),
        target: non_empty(player),
        ..Default::default()
    })
}

fn store(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let item_id = take(&mut s, "' [", "]")?;
    let by = take(&mut s, "by '", "'");
    let class = take(&mut s, "Class[", "]")?;
    Some(LogEvent {
        kind: kind::STORE,
        item: non_empty(class),
        target: by.and_then(non_empty),
        ref_id: non_empty(item_id),
        ..Default::default()
    })
}

fn qt_arrived(tag: &str, body: &str) -> Option<LogEvent> {
    let vehicle = body.split('|').nth(2)?.trim();
    let (name, id) = match vehicle.rsplit_once('[') {
        Some((name, id)) => (name, id.trim_end_matches(']')),
        None => (vehicle, ""),
    };
    let state = tag.split_once(" - ").map_or(tag, |(_, t)| t);
    Some(LogEvent {
        kind: kind::QT_ARRIVED,
        subject: non_empty(&entity(name, id).0),
        state: non_empty(state),
        ref_id: non_empty(id),
        ..Default::default()
    })
}

fn boundary_violation(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let vehicle = take(&mut s, "'", "'")?;
    let id = take(&mut s, "[", "]")?;
    let state = if s.contains("starting countdown") {
        "countdown"
    } else if s.contains("being destroyed") {
        "destroyed"
    } else {
        return None;
    };
    let zone = take(&mut s, "in zone '", "'");
    Some(LogEvent {
        kind: kind::BOUNDARY_VIOLATION,
        subject: Some(entity(vehicle, id).0),
        zone: zone.and_then(known),
        state: Some(state.to_string()),
        ref_id: Some(id.to_string()),
        ..Default::default()
    })
}

fn login_character(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let geid = take(&mut s, "geid ", " ")?;
    let name = take(&mut s, " - name ", " - state ")?;
    let state = take(&mut s, "", " ")?;
    Some(LogEvent {
        kind: kind::LOGIN_CHARACTER,
        subject: non_empty(name),
        ref_id: non_empty(geid),
        state: Some(short_state(state, "STATE_")),
        ..Default::default()
    })
}

/// Each disconnect is logged once per side of the connection; the client's is the one kept.
fn disconnect(body: &str) -> Option<LogEvent> {
    if !body.contains("hostType=\"GameClient\"") {
        return None;
    }
    let mut s = body;
    let cause = take(&mut s, "cause=", " ")?;
    let reason = take(&mut s, "reason=\"", "\"")?;
    let map = take(&mut s, "map=\"", "\"");
    let gamerules = take(&mut s, "gamerules=\"", "\"");
    let session = take(&mut s, "session=", " ");
    let nickname = take(&mut s, "nickname=\"", "\"");
    let uptime = take(&mut s, "uptime_secs=", " ").and_then(|u| u.parse::<f64>().ok());
    Some(LogEvent {
        kind: kind::DISCONNECT,
        subject: nickname.and_then(non_empty),
        state: non_empty(reason),
        ref_id: session.and_then(non_empty),
        detail: Some(json!({ "cause": cause, "map": map, "gamerules": gamerules, "uptime_secs": uptime }).to_string()),
        ..Default::default()
    })
}

/// The server side of a disconnect the server started (`Remote Disconnect - ...`). The client writes no line of its
/// own for these, so this is the only record of a logout or an inactivity kick.
fn server_left(body: &str) -> Option<LogEvent> {
    if !body.contains("hostType=\"Replicant\"") {
        return None;
    }
    let mut s = body;
    let cause = take(&mut s, "cause=", " ")?;
    let reason = take(&mut s, "reason=\"", "\"")?;
    let detail = reason.strip_prefix("Remote Disconnect")?.trim_start_matches([' ', '-']).trim();
    let gamerules = take(&mut s, "gamerules=\"", "\"");
    let session = take(&mut s, "session=", " ");
    let lower = detail.to_ascii_lowercase();
    let state = if lower.contains("player requested disconnect") {
        "logout".to_string()
    } else if lower.contains("player inactive") {
        "kicked_inactive".to_string()
    } else {
        detail.to_string()
    };
    Some(LogEvent {
        kind: kind::SERVER_LEFT,
        state: non_empty(&state),
        ref_id: session.and_then(non_empty),
        detail: Some(json!({ "cause": cause, "reason": reason, "gamerules": gamerules }).to_string()),
        ..Default::default()
    })
}

/// The client's replication model finished loading a map: `SC_Default` is the universe, `SC_Frontend` the menu.
/// The same step is logged again by the network establisher, which is ignored.
fn game_mode(body: &str) -> Option<LogEvent> {
    if !body.contains("establisher=\"CReplicationModel\"") {
        return None;
    }
    let mut s = body;
    let gamerules = take(&mut s, "gamerules=\"", "\"")?;
    let session = take(&mut s, "sessionId=\"", "\"");
    let state = match gamerules {
        "SC_Default" => "pu".to_string(),
        "SC_Frontend" => "menu".to_string(),
        other => other.to_ascii_lowercase(),
    };
    Some(LogEvent {
        kind: kind::GAME_MODE,
        state: non_empty(&state),
        ref_id: session.and_then(non_empty),
        ..Default::default()
    })
}

/// `CSystem::Quit invoked with - cause=30016, reason=Quit via console command, exitCode=0, ...`
fn quit(body: &str) -> Option<LogEvent> {
    let mut s = body;
    let cause = take(&mut s, "cause=", ",");
    let reason = take(&mut s, "reason=", ",")?.trim();
    let exit_code = take(&mut s, "exitCode=", ",").and_then(|c| c.trim().parse::<i64>().ok());
    let state = if reason.eq_ignore_ascii_case("Quit via console command") {
        "console".to_string()
    } else if reason.eq_ignore_ascii_case("User closed the application") {
        "user_closed".to_string()
    } else {
        reason.to_string()
    };
    Some(LogEvent {
        kind: kind::QUIT,
        state: non_empty(&state),
        detail: Some(json!({ "reason": reason, "exit_code": exit_code, "cause": cause }).to_string()),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(line: &str) -> LogEvent {
        let events = LogParser::new().parse_line(line);
        assert_eq!(events.len(), 1, "{line}");
        events.into_iter().next().unwrap()
    }

    fn detail(e: &LogEvent) -> serde_json::Value {
        serde_json::from_str(e.detail.as_deref().unwrap()).unwrap()
    }

    #[test]
    fn an_npc_kill() {
        let e = one("<2025-08-17T07:47:47.799Z> [Notice] <Actor Death> CActor::Kill: 'NPC_Archetypes-Male-Human-Civilians-Utilitarian-Drug_Cook_Utilitarian_04_5569922892049' [5569922892049] in zone 'OOC_Stanton_1_Hurston' killed by 'MrKraken' [202153875240] using 'Krig_BallisticGatling_Bespoke_S4_5569922870764' [Class Krig_BallisticGatling_Bespoke_S4] with damage type 'Bullet' from direction x: 0.878687, y: 0.419368, z: -0.228121 [Team_ActorTech][Actor]");
        assert_eq!(e.kind, kind::KILL);
        assert_eq!(e.subject.as_deref(), Some("NPC_Archetypes-Male-Human-Civilians-Utilitarian-Drug_Cook_Utilitarian_04"));
        assert_eq!(e.target.as_deref(), Some("MrKraken"));
        assert_eq!(e.item.as_deref(), Some("Krig_BallisticGatling_Bespoke_S4"));
        assert_eq!(e.zone.as_deref(), Some("OOC_Stanton_1_Hurston"));
        assert_eq!(e.state.as_deref(), Some("Bullet"));
        let d = detail(&e);
        assert_eq!(d["victim_kind"], "npc");
        assert_eq!(d["killer_kind"], "player");
        assert_eq!(d["self_inflicted"], false);
        assert_eq!(d["direction"][0], 0.878687);
        assert!(e.at_ms > 0);
    }

    #[test]
    fn creature_player_and_self_kills_are_told_apart() {
        let creature = one("<2025-08-17T07:47:47.799Z> [Notice] <Actor Death> CActor::Kill: 'vlk_adult_irradiated_5569922892049' [5569922892049] in zone 'Z' killed by 'MrKraken' [202153875240] using 'behr_smg_ballistic_01_black01_1' [Class behr_smg_ballistic_01_black01] with damage type 'Bullet' from direction x: 0.0, y: 0.0, z: 0.0 [Team_ActorTech][Actor]");
        assert_eq!(detail(&creature)["victim_kind"], "creature");

        let player = one("<2025-08-17T07:47:47.799Z> [Notice] <Actor Death> CActor::Kill: 'SomePilot' [201962463457] in zone 'Z' killed by 'MrKraken' [202153875240] using 'unknown' [Class unknown] with damage type 'Bullet' from direction x: 0.0, y: 0.0, z: 0.0 [Team_ActorTech][Actor]");
        assert_eq!(detail(&player)["victim_kind"], "player");
        assert_eq!(player.item, None, "an unknown weapon is no weapon");

        let suicide = one("<2025-08-17T07:47:47.799Z> [Notice] <Actor Death> CActor::Kill: 'MrKraken' [202153875240] in zone 'Z' killed by 'MrKraken' [202153875240] using 'unknown' [Class unknown] with damage type 'Suicide' from direction x: 0.000000, y: 0.000000, z: 0.000000 [Team_ActorTech][Actor]");
        assert_eq!(detail(&suicide)["self_inflicted"], true);
        assert_eq!(suicide.state.as_deref(), Some("Suicide"));
    }

    #[test]
    fn a_vehicle_destruction() {
        let e = one("<2025-08-17T07:38:42.538Z> [Notice] <Vehicle Destruction> CVehicle::OnAdvanceDestroyLevel: Vehicle 'DRAK_Caterpillar_PU_AI_CIV_5574154701498' [5574154701498] in zone 'Hangar_LargeFront_RestStop_5569922877442' [pos x: -12.188386, y: -46.001921, z: 14.899444 vel x: -3.811745, y: -0.142331, z: -2.063449] driven by 'unknown' [0] advanced from destroy level 0 to 2 caused by 'DRAK_Caterpillar_PU_AI_CIV_5574154701498' [5574154701498] with 'SelfDestruct' [Team_CGP4][Vehicle]");
        assert_eq!(e.kind, kind::VEHICLE_DESTROYED);
        assert_eq!(e.subject.as_deref(), Some("DRAK_Caterpillar_PU_AI_CIV"));
        assert_eq!(e.state.as_deref(), Some("SelfDestruct"));
        assert_eq!(e.zone.as_deref(), Some("Hangar_LargeFront_RestStop_5569922877442"));
        let d = detail(&e);
        assert_eq!((d["from"].as_u64(), d["to"].as_u64()), (Some(0), Some(2)));
        assert!(d["driver"].is_null());
        assert_eq!(d["position"][1], -46.001921);
    }

    #[test]
    fn mission_lines() {
        let objective = one("<2026-12-19T09:13:10.065Z> [Notice] <ObjectiveUpserted> Received ObjectiveUpserted push message for: mission_id 8414be21-3aef-4257-9a61-181551eacc7c - objective_id f54608c0-0e26-fbd5-dd2e-a682cfc7f6a2 - state MISSION_OBJECTIVE_STATE_INPROGRESS - created 1 - flags=MarkerHidden|DisplayMarkerDistance| [Team_GameServices][Missions]");
        assert_eq!(objective.kind, kind::MISSION_OBJECTIVE);
        assert_eq!(objective.state.as_deref(), Some("inprogress"));
        assert_eq!(objective.ref_id.as_deref(), Some("8414be21-3aef-4257-9a61-181551eacc7c"));
        assert_eq!(detail(&objective)["created"], true);

        let ended = one("<2026-04-06T09:55:04.341Z> [Notice] <MissionEnded> Received MissionEnded push message for: mission_id 41d0a0f4-968e-414e-b20d-0ef650fee0e0 - mission_state MISSION_STATE_COMPLETED [Team_GameServices][Missions]");
        assert_eq!((ended.kind, ended.state.as_deref()), (kind::MISSION_END, Some("completed")));

        let result = one("<2026-04-06T09:55:04.341Z> [Notice] <EndMission> Ending mission for player. MissionId[41d0a0f4-968e-414e-b20d-0ef650fee0e0] Player[MrKraken] PlayerId[202153875240] CompletionType[Complete] Reason[Mission Ended] [Team_MissionFeatures][Missions]");
        assert_eq!(result.kind, kind::MISSION_RESULT);
        assert_eq!(result.state.as_deref(), Some("complete"));
        assert_eq!(result.item.as_deref(), Some("Mission Ended"));
        assert_eq!(result.target.as_deref(), Some("MrKraken"));

        let left = one("<2026-12-19T13:47:29.623Z> [Notice] <PlayerLeft> Received PlayerLeft push message for: mission_id 471a9563-8f35-449b-9b43-db5b9f916c5e - player_id 204502569227 [Team_GameServices][Missions]");
        assert_eq!(left.kind, kind::MISSION_LEFT);
        assert_eq!((left.ref_id.as_deref(), left.target.as_deref()), (Some("471a9563-8f35-449b-9b43-db5b9f916c5e"), Some("204502569227")));
    }

    #[test]
    fn notifications() {
        let contract = one("<2026-12-19T08:23:21.389Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Contract Accepted:  Ship In Distress <EM4>[300 Rep] [BP]</EM4>: \" [0] to queue. New queue size: 1, MissionId: [58d64f75-3d6d-47da-8296-a6e63060020e], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!(contract.kind, kind::CONTRACT_ACCEPTED);
        assert_eq!(contract.subject.as_deref(), Some("Ship In Distress"));
        assert_eq!(contract.ref_id.as_deref(), Some("58d64f75-3d6d-47da-8296-a6e63060020e"));
        let d = detail(&contract);
        assert_eq!((d["reputation"].as_i64(), d["blueprint"].as_bool()), (Some(300), Some(true)));

        let missing = one("<2026-12-19T08:23:21.389Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Contract Accepted:  Missing: Takafumi Alluri <EM4>[250 Rep]</EM4>: \" [0] to queue. New queue size: 1, MissionId: [58d64f75-3d6d-47da-8296-a6e63060020f], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!(missing.subject.as_deref(), Some("Missing: Takafumi Alluri"));
        assert_eq!(detail(&missing)["blueprint"], false);

        let objective = one("<2026-12-19T08:23:21.389Z> [Notice] <SHUDEvent_OnNotification> Added notification \"New Objective: Go To Ship in Distress: \" [1] to queue. New queue size: 2, MissionId: [58d64f75-3d6d-47da-8296-a6e63060020e], ObjectiveId: [ed7a1b7f-fcbb-804d-98f7-6e63223bb6c1] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!(objective.kind, kind::OBJECTIVE_NEW);
        assert_eq!(objective.subject.as_deref(), Some("Go To Ship in Distress"));
        assert_eq!(objective.item.as_deref(), Some("ed7a1b7f-fcbb-804d-98f7-6e63223bb6c1"));

        let armistice = one("<2026-12-19T08:52:00.000Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Entering Armistice Zone - Combat Prohibited: \" [2] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!(armistice.kind, kind::ZONE_CHANGE);
        assert_eq!((armistice.subject.as_deref(), armistice.state.as_deref()), (Some("Armistice Zone"), Some("entered")));
        assert_eq!(detail(&armistice)["note"], "Combat Prohibited");

        let left = one("<2026-12-19T08:52:57.087Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Leaving Private Property: \" [2] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!((left.subject.as_deref(), left.state.as_deref()), (Some("Private Property"), Some("left")));
        assert_eq!(left.detail, None);

        let jurisdiction = one("<2026-12-19T08:52:57.087Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Entered Ungoverned Jurisdiction: \" [2] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!(jurisdiction.subject.as_deref(), Some("Ungoverned Jurisdiction"));

        assert!(LogParser::new().parse_line("<2026-12-19T08:52:57.087Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Downloading: <= UNINITIALIZED =>\" [3] to queue. New queue size: 1, MissionId: [], ObjectiveId: [] [Team]").is_empty());
        assert!(LogParser::new().parse_line("<2026-12-19T09:10:00.102Z> [Notice] <UpdateNotificationItem> Notification \"Entering Armistice Zone\"").is_empty(), "repeats are ignored");
        assert!(LogParser::new().parse_line("<2026-12-19T09:10:00.095Z>    \"You have joined channel 'Origin M80 : MrKraken'.").is_empty(), "continuation lines are ignored");
    }

    #[test]
    fn inventory_and_insurance() {
        let claim = one("<2026-04-06T09:03:20.037Z> [Notice] <CWallet::ProcessClaimToNextStep> New Insurance Claim Request - entitlementURN: urn:sc:global:entitlement:uuid:e684ad4b-a196-5168-bb61-3ec025d9b85f, requestId : 1 [Team_GameServices][Transaction]");
        assert_eq!(claim.kind, kind::INSURANCE_CLAIM);
        assert_eq!(claim.subject.as_deref(), Some("urn:sc:global:entitlement:uuid:e684ad4b-a196-5168-bb61-3ec025d9b85f"));
        assert_eq!(claim.ref_id.as_deref(), Some("1"));

        let equip = one("<2026-04-06T08:39:44.722Z> [Notice] <EquipItem> Request[47] equip from Inventory[202153875240:Location:2026442305] Class[vgl_undersuit_01_01_13] Rank[amovhxhhuyoon] Port[Body_ItemPort:Armor_Undersuit] DependentRequest[4294967295] PostAction[None] [Team_CoreGameplayFeatures][Inventory]");
        assert_eq!(equip.kind, kind::EQUIP);
        assert_eq!(equip.item.as_deref(), Some("vgl_undersuit_01_01_13"));
        assert_eq!(equip.subject.as_deref(), Some("Body_ItemPort:Armor_Undersuit"));

        let store = one("<2026-04-06T08:39:19.972Z> [Notice] <StoreItem> Request[41] store 'dmc_frontier_gloves_01_01_15_9730543433777' [9730543433777] by 'MrKraken' [202153875240] To Inventory[INVALID] Class[dmc_frontier_gloves_01_01_15] Rank[amovhxhhuytbx] ItemsCount[3880] [Team_CoreGameplayFeatures][Inventory]");
        assert_eq!(store.kind, kind::STORE);
        assert_eq!(store.item.as_deref(), Some("dmc_frontier_gloves_01_01_15"));
        assert_eq!(store.target.as_deref(), Some("MrKraken"));
        assert_eq!(store.ref_id.as_deref(), Some("9730543433777"));

        let line = |status: &str| format!("<2026-12-24T13:57:00.581Z> [Notice] <AttachmentReceived> Player[Pilot] Attachment[behr_rifle_ballistic_03_1023595568903, behr_rifle_ballistic_03, 1023595568903] Status[{status}] Port[wep_stocked_3] Elapsed[36.1] [Team_CoreGameplayFeatures][Inventory]");
        let attached = one(&line("persistent"));
        assert_eq!(attached.kind, kind::ATTACHED);
        assert_eq!(attached.item.as_deref(), Some("behr_rifle_ballistic_03"));
        assert_eq!(attached.subject.as_deref(), Some("wep_stocked_3"));
        assert_eq!(attached.ref_id.as_deref(), Some("1023595568903"));
        assert_eq!(attached.target.as_deref(), Some("Pilot"));
        assert!(LogParser::new().parse_line(&line("local")).is_empty(), "placeholders are ignored");
    }

    #[test]
    fn quantum_arrival_and_boundary_violation() {
        let qt = one("<2026-04-06T09:50:59.143Z> [Notice] <Quantum Drive Arrived - Arrived at Final Destination> [ItemNavigation][CL][15036] | NOT AUTH | RSI_Aurora_Mk2_9812813042788[9812813042788]|CSCItemNavigation::OnQuantumDriveArrived|Quantum Drive has arrived at final destination [Team_CGP4][QuantumTravel]");
        assert_eq!(qt.kind, kind::QT_ARRIVED);
        assert_eq!(qt.subject.as_deref(), Some("RSI_Aurora_Mk2"));
        assert_eq!(qt.state.as_deref(), Some("Arrived at Final Destination"));

        let countdown = one("<2026-04-06T13:57:32.107Z> [Notice] <Boundary Violation> CVehicle::CheckForOceanCollision: 'Default_35027' [35027] starting countdown (3.000000s) due to intersecting with ocean in zone 'pyro2' [pos x: 0.000000, y: 0.000000, z: 0.000000 vel x: 0.000000, y: 0.000000, z: 0.000000] with radius 0.000000 < 529500.000000 where last frame time was 21.829700ms [Team_CGP4][Vehicle]");
        assert_eq!((countdown.state.as_deref(), countdown.zone.as_deref()), (Some("countdown"), Some("pyro2")));
        let destroyed = one("<2026-04-06T13:57:35.045Z> [Notice] <Boundary Violation> CVehicle::CheckForOceanCollision: 'Default_35027' [35027] being destroyed due to intersecting with ocean in zone 'pyro2' [pos x: 0.0, y: 0.0, z: 0.0 vel x: 0.0, y: 0.0, z: 0.0] with radius 0.0 < 5.0 where last frame time was 17.3ms [Team_CGP4][Vehicle]");
        assert_eq!(destroyed.state.as_deref(), Some("destroyed"));
    }

    #[test]
    fn character_and_disconnect() {
        let ch = one("<2026-12-19T08:09:51.597Z> [Notice] <AccountLoginCharacterStatus_Character> Character: createdAt 1797613137588 - updatedAt 1797613138052 - geid 204502569227 - accountId 1950785 - name MrKraken - state STATE_CURRENT [Team_GameServices][Login]");
        assert_eq!(ch.kind, kind::LOGIN_CHARACTER);
        assert_eq!((ch.subject.as_deref(), ch.state.as_deref(), ch.ref_id.as_deref()), (Some("MrKraken"), Some("current"), Some("204502569227")));

        let client = "<2026-12-19T08:12:38.014Z> [Notice] <Channel Disconnected> cause=30076 reason=\"DisconnectLight\" frame=9649 isRemote=0 viewState=eCVS_InGame map=\"megamap\" gamerules=\"SC_Frontend\" hostType=\"GameClient\" remoteAddr=<local>:16 localAddr=<local>:12300 connection={2, 0} session=117f17d0b4b0468b node_id=00000000-0000-0000-0000-0000001dc441 nickname=\"MrKraken\" playerGEID=204502569227 uptime_secs=161.794510 [Team_Network][Network]";
        let d = one(client);
        assert_eq!((d.subject.as_deref(), d.state.as_deref(), d.ref_id.as_deref()), (Some("MrKraken"), Some("DisconnectLight"), Some("117f17d0b4b0468b")));
        assert_eq!(detail(&d)["uptime_secs"], 161.79451);
        assert!(LogParser::new().parse_line(&client.replace("GameClient", "Replicant")).is_empty(), "only the client side is kept");
    }

    #[test]
    fn logouts_kicks_game_modes_and_quits() {
        let line = |reason: &str| format!("<2026-12-22T04:01:52.924Z> [Notice] <Channel Disconnected> cause=30016 reason=\"Remote Disconnect - {reason}\" frame=1207466 isRemote=1 viewState=eCVS_InGame map=\"megamap\" gamerules=\"SC_Default\" hostType=\"Replicant\" remoteAddr=192.0.2.1:64313 localAddr=0.0.0.0:64090 connection={{3, 1}} session=117f17d0b4b0468b node_id=814def9e-3f25-3657-088d-ed9acd4ba6bb nickname=\"MrKraken\" playerGEID=204502569227 uptime_secs=744.424683 [Team_Network][Network][Gateway][Disconnection]");
        let logout = one(&line("Player requested disconnect"));
        assert_eq!((logout.kind, logout.state.as_deref()), (kind::SERVER_LEFT, Some("logout")));
        assert_eq!(logout.ref_id.as_deref(), Some("117f17d0b4b0468b"));
        assert_eq!(one(&line("player inactive")).state.as_deref(), Some("kicked_inactive"));
        assert_eq!(one(&line("Server shutting down")).state.as_deref(), Some("Server shutting down"));

        let pu = one("<2026-12-21T22:17:26.069Z> [Notice] <Context Establisher Done> establisher=\"CReplicationModel\" runningTime=38.37 map=\"megamap\" gamerules=\"SC_Default\" sessionId=\"020f919b-1743-0349-a4dc-d2bf6c029b7d\" [Team_Network][Network][Replication][Loading][Persistence]");
        assert_eq!((pu.kind, pu.state.as_deref()), (kind::GAME_MODE, Some("pu")));
        assert_eq!(pu.ref_id.as_deref(), Some("020f919b-1743-0349-a4dc-d2bf6c029b7d"));
        let menu = one("<2026-12-21T22:16:06.094Z> [Notice] <Context Establisher Done> establisher=\"CReplicationModel\" runningTime=2.757741 map=\"megamap\" gamerules=\"SC_Frontend\" sessionId=\"020f919b-1743-0349-a4dc-d2bf6c029b7d\" [Team_Network][Network][Replication][Loading][Persistence]");
        assert_eq!(menu.state.as_deref(), Some("menu"));
        assert!(
            LogParser::new().parse_line("<2026-12-21T22:16:06.095Z> [Notice] <Context Establisher Done> establisher=\"Network\" runningTime=2.758071 map=\"megamap\" gamerules=\"SC_Frontend\" sessionId=\"117f17d0b4b0468b\" [Team_Network]").is_empty(),
            "the network establisher repeats the step"
        );

        let quit = one("<2026-12-22T04:01:59.569Z> [Notice] <SystemQuit> CSystem::Quit invoked with - cause=30016, reason=Quit via console command, exitCode=0, thread id=34260, main thread id=34260 [Team_Unknown][System]");
        assert_eq!((quit.kind, quit.state.as_deref()), (kind::QUIT, Some("console")));
        assert_eq!(detail(&quit)["exit_code"], 0);
        let closed = one("<2026-12-19T22:21:26.940Z> [Notice] <SystemQuit> CSystem::Quit invoked with - cause=30016, reason=User closed the application, exitCode=0, thread id=25812, main thread id=25812 [Team_Unknown][System]");
        assert_eq!(closed.state.as_deref(), Some("user_closed"));
    }

    #[test]
    fn the_header_becomes_one_session_start() {
        let mut parser = LogParser::new();
        let lines = [
            "<2026-12-19T08:09:38.115Z> BackupNameAttachment=\" Build(13468618) 19 Dec 26 (08 09 32)\"  -- used by backup system",
            "<2026-12-19T08:09:38.115Z> Log started on Sat Dec 19 08:09:38 2026",
            "<2026-12-19T08:09:38.115Z> Built on Dec 18 2026 16:08:56",
            "<2026-12-19T08:09:38.115Z> FileVersion: 5.0.205.33738",
            "<2026-12-19T08:09:38.115Z> Host CPU: Intel(R) Core(TM) i9-14900K",
            "<2026-12-19T08:09:38.115Z> [Trace] Environment:   PUB",
            "<2026-12-19T08:09:38.115Z> [Trace] @session:      'c5b582c8-8758-7546-90fe-4128916a23c7'",
            "<2026-12-19T08:09:38.115Z> [Trace] @env_session:  'pub-sc-alpha-500-13459838'",
            "<2026-12-19T08:09:38.115Z> [Trace] @host_session: 'local_shard'",
            "<2026-12-19T08:09:38.115Z> [Trace] Instance-Logs: https://example.invalid",
        ];
        for line in lines {
            assert!(parser.parse_line(line).is_empty(), "{line}");
        }
        let events = parser.parse_line("<2026-12-19T08:09:38.117Z> ===============================================================");
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.kind, kind::SESSION_START);
        assert_eq!(e.subject.as_deref(), Some("5.0.205.33738"));
        assert_eq!(e.state.as_deref(), Some("PUB"));
        assert_eq!(e.ref_id.as_deref(), Some("c5b582c8-8758-7546-90fe-4128916a23c7"));
        let d = detail(e);
        assert_eq!((d["env_session"].as_str(), d["host_session"].as_str()), (Some("pub-sc-alpha-500-13459838"), Some("local_shard")));
        assert!(parser.parse_line("<2026-12-19T08:09:38.118Z> ===").is_empty(), "the header is only emitted once");
    }

    #[test]
    fn shop_lines_carry_the_total_price() {
        let buy = one("<2026-12-19T02:17:27.059Z> [Notice] <CEntityComponentShopUIProvider::SendShopBuyRequest> Sending SShopBuyRequest - playerId[204502569227] shopId[991526875771] shopName[SCShop_WeaponsArmor_NyxSocial] kioskId[991526875767] client_price[64753.000000] itemClassGUID[dbd68e25-d363-46ad-a924-be7337fd8305] itemName[behr_rifle_ballistic_03_mag] quantity[221]  [Team_CoreGameplayFeatures][Shops][UI]");
        assert_eq!(buy.kind, kind::SHOP_BUY);
        assert_eq!((buy.subject.as_deref(), buy.item.as_deref()), (Some("SCShop_WeaponsArmor_NyxSocial"), Some("behr_rifle_ballistic_03_mag")));
        assert_eq!(detail(&buy)["price"], 64753.0);
        assert_eq!(detail(&buy)["quantity"], 221.0);

        let drink = one("<2026-12-19T02:16:46.476Z> [Notice] <CEntityComponentShoppingProvider::SendStandardItemBuyRequest> Sending SShopBuyRequest - playerId[1] shopId[990896978421] shopName[SCShop_XS_Food_MREStall] kioskId[0] client_price[6.000000] itemClassGUID[6fb96ac8] itemName[Drink_bottle_cruz_01_dark_a] quantity[1] currencyType[UEC] [Team_CoreGameplayFeatures][Shops][UI]");
        assert_eq!((drink.kind, drink.state.as_deref(), detail(&drink)["price"].as_f64()), (kind::SHOP_BUY, Some("UEC"), Some(6.0)));

        let sell = one("<2026-10-18T16:51:43.107Z> [Notice] <CEntityComponentShopUIProvider::SendShopSellRequest> Sending SShopSellRequest - playerId[1] shopId[862779532918] shopName[SCShop_Contraband] kioskId[862779532919] client_price[14.000000] itemClassGUID[7d50] itemName[crlf_consumable_healing_01] quantity[1]  [Team_CoreGameplayFeatures][Shops][UI]");
        assert_eq!((sell.kind, detail(&sell)["price"].as_f64()), (kind::SHOP_SELL, Some(14.0)));

        let cargo = one("<2026-10-20T12:35:26.874Z> [Notice] <CEntityComponentCommodityUIProvider::SendCommoditySellRequest> Sending SShopCommoditySellRequest - playerId[1] shopId[876150633677] shopName[SCShop_AdminOffice_GrimHex] kioskId[876150633675] amount[30000.000000] resourceGUID[167d] autoLoading[0] quantity[1] transactionMode[Entities] Cargo Box Data:  [Team_CoreGameplayFeatures][Shops][UI]");
        assert_eq!((cargo.kind, detail(&cargo)["price"].as_f64()), (kind::COMMODITY_SELL, Some(30000.0)));

        let refinery = one("<2026-10-31T17:07:53.863Z> [Notice] <CEntityComponentMiningShopUIProvider::OnRefineryRequest> Sending SShopRefineryRequest - playerId[1] shopId[906739103782] shopName[SCShop_RefineryAdmin_ORE] kioskId[906739103780] request[] currencyType[UEC] [Team_CoreGameplayFeatures][Shops][UI]");
        assert_eq!((refinery.kind, refinery.subject.as_deref()), (kind::SHOP_REFINERY, Some("SCShop_RefineryAdmin_ORE")));
        assert!(detail(&refinery)["price"].is_null());

        let rental = one("<2026-11-13T16:22:57.691Z> [Notice] <CEntityComponentShoppingProvider::SendRentalRequest> Sending SShopRentalRequest - playerId[1] shopId[926773608824] shopName[SCShop_IAE_Rentals] kioskId[926773608810] client_price[0.000000] itemClassGUID[d26b] itemName[RSI_Constellation_Mk5_Centaurus] offering[0] currencyType[UEC] [Team_CoreGameplayFeatures][Shops][UI]");
        assert_eq!(rental.kind, kind::SHOP_RENTAL);
    }

    #[test]
    fn claims_and_refuel_notices() {
        let claim = one("<2026-12-19T13:23:33.329Z> [Notice] <Claim request sent> Sending claim request [41b951eb-b5ba-3eed-24c8-4f8517b873bd] to server for entitlement [urn:sc:platform:entitlement:uuid:9083ebd6]. Expedited: 1 [Team_GameServices][ASOP][Entitlement][Insurance]");
        assert_eq!((claim.kind, claim.ref_id.as_deref()), (kind::CLAIM_REQUEST, Some("41b951eb-b5ba-3eed-24c8-4f8517b873bd")));
        assert_eq!(detail(&claim)["expedited"], true);
        let result = one("<2026-12-19T13:23:34.447Z> [Notice] <RmTokenResponseClaim> Received claim response [41b951eb-b5ba-3eed-24c8-4f8517b873bd] from server, result: Success [Team_GameServices][Insurance][Entitlement][ASOP]");
        assert_eq!((result.kind, result.state.as_deref()), (kind::CLAIM_RESULT, Some("success")));

        let accepted = one("<2026-12-17T13:36:39.824Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Refuel Request Accepted: <= UNINITIALIZED =>\" [27] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!((accepted.kind, accepted.state.as_deref()), (kind::REFUEL_REQUEST, Some("accepted")));
        let complete = one("<2026-12-17T13:40:00.000Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Refuel Request Complete: <= UNINITIALIZED =>\" [28] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]");
        assert_eq!(complete.state.as_deref(), Some("complete"));
    }

    #[test]
    fn noise_is_ignored() {
        let mut parser = LogParser::new();
        for line in [
            "<2026-12-19T08:13:01.019Z> [Notice] <StatObjLoad 0x800 Format> 'Data/x.cgf' - File exists in P4K [Team_Graphics][CoreTech]",
            "<2026-12-19T08:13:01.609Z> [Notice] <OM Nav Point Registering> OM 1 parent 2 type 2 [Team_CGP4][QuantumTravel]",
            "not a log line",
            "",
        ] {
            assert!(parser.parse_line(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn the_same_line_hashes_the_same() {
        let line = "<2026-04-06T09:55:04.341Z> [Notice] <MissionEnded> Received MissionEnded push message for: mission_id 41d0a0f4-968e-414e-b20d-0ef650fee0e0 - mission_state MISSION_STATE_COMPLETED [Team]";
        assert_eq!(one(line).line_hash, one(line).line_hash);
        assert_ne!(one(line).line_hash, one(&line.replace("COMPLETED", "FAILED")).line_hash);
    }

    #[test]
    fn blueprint_awards_are_parsed_once() {
        let nil = "MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team]";
        let award = format!("<2026-12-19T09:10:00.095Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Received Blueprint: Testudo Legs Turfwar: \" [45] to queue. New queue size: 1, {nil}");
        let events = LogParser::new().parse_line(&award);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, kind::BLUEPRINT_RECEIVED);
        assert_eq!(events[0].subject.as_deref(), Some("Testudo Legs Turfwar"));
        assert_eq!(events[0].ref_id, None);

        let quoted = award.replace("Testudo Legs Turfwar", "BR-2 \"Purgatory Camo\" Shotgun");
        let events = LogParser::new().parse_line(&quoted);
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].subject.as_deref(), Some("BR-2 \"Purgatory Camo\" Shotgun"));

        let repeat = "<2026-12-19T09:10:00.102Z> [Notice] <UpdateNotificationItem> Notification \"Received Blueprint: Testudo Legs Turfwar: \"";
        assert!(LogParser::new().parse_line(repeat).is_empty(), "repeats are ignored");
    }
}
