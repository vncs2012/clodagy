//! Accounting for the usage already present in the CLI's protocol.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
}
impl Tokens {
    pub fn cache(self) -> u64 {
        self.cache_read.saturating_add(self.cache_write)
    }
    pub fn total(self) -> u64 {
        self.input
            .saturating_add(self.cache())
            .saturating_add(self.output)
    }
    fn add(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_add(other.input),
            cache_read: self.cache_read.saturating_add(other.cache_read),
            cache_write: self.cache_write.saturating_add(other.cache_write),
            output: self.output.saturating_add(other.output),
        }
    }
    fn delta(self, before: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(before.input)?,
            cache_read: self.cache_read.checked_sub(before.cache_read)?,
            cache_write: self.cache_write.checked_sub(before.cache_write)?,
            output: self.output.checked_sub(before.output)?,
        })
    }
    fn codex(value: &Value) -> Option<Self> {
        let cache_read = value["cachedInputTokens"].as_u64().unwrap_or(0);
        let cache_write = value["cacheWriteInputTokens"].as_u64().unwrap_or(0);
        Some(Self {
            input: value["inputTokens"]
                .as_u64()?
                .checked_sub(cache_read)?
                .checked_sub(cache_write)?,
            cache_read,
            cache_write,
            output: value["outputTokens"].as_u64()?,
        })
    }
    fn claude(value: &Value, by_model: bool) -> Option<Self> {
        let [input, read, write, output] = if by_model {
            [
                "inputTokens",
                "cacheReadInputTokens",
                "cacheCreationInputTokens",
                "outputTokens",
            ]
        } else {
            [
                "input_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
                "output_tokens",
            ]
        };
        Some(Self {
            input: value[input].as_u64()?,
            cache_read: value[read].as_u64().unwrap_or(0),
            cache_write: value[write].as_u64().unwrap_or(0),
            output: value[output].as_u64()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Total {
    pub tokens: Option<Tokens>,
    pub searches: u64,
    pub usd_micros: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_equivalent_micros: Option<u64>,
    pub credit_micros: Option<u64>,
    pub subscription: bool,
    pub partial: bool,
}
impl Total {
    /// The CLI session may span multiple reviewed rounds. An unchanged meter
    /// is not evidence of a zero-cost turn.
    fn since(self, earlier: Self) -> Self {
        let difference = |value: Option<u64>, before: Option<u64>| {
            value
                .filter(|_| value != before)
                .and_then(|n| n.checked_sub(before.unwrap_or(0)))
        };
        let tokens = self
            .tokens
            .and_then(|t| t.delta(earlier.tokens.unwrap_or_default()))
            .filter(|t| t.total() > 0);
        Self {
            tokens,
            searches: self.searches.saturating_sub(earlier.searches),
            usd_micros: difference(self.usd_micros, earlier.usd_micros),
            api_equivalent_micros: difference(
                self.api_equivalent_micros,
                earlier.api_equivalent_micros,
            ),
            credit_micros: difference(self.credit_micros, earlier.credit_micros),
            subscription: self.subscription,
            partial: self.partial || tokens.is_none(),
        }
    }

    pub fn add(&mut self, other: Self) {
        if let Some(tokens) = other.tokens {
            self.tokens = Some(self.tokens.unwrap_or_default().add(tokens));
        }
        self.searches = self.searches.saturating_add(other.searches);
        fn merge(a: &mut Option<u64>, b: Option<u64>) {
            if let Some(value) = b {
                *a = Some(a.unwrap_or_default().saturating_add(value));
            }
        }
        merge(&mut self.usd_micros, other.usd_micros);
        merge(&mut self.api_equivalent_micros, other.api_equivalent_micros);
        merge(&mut self.credit_micros, other.credit_micros);
        self.subscription |= other.subscription;
        self.partial |= other.partial;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Turn {
    epoch: u64,
    key: String,
    pub number: u64,
    pub label: String,
    pub agent: String,
    pub time: u64,
    pub total: Total,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    epoch: u64,
    #[serde(default)]
    serial: u64,
    pub total: Total,
    pub turns: VecDeque<Turn>,
    pub agents: Vec<(String, Total)>,
    pub context: Option<(u64, u64)>,
    #[serde(default)]
    quote: (Option<u64>, Option<u64>),
}

#[derive(Default, Copy, Clone)]
pub(crate) struct Reading {
    serial: u64,
    total: Total,
}

impl Ledger {
    pub(crate) fn reading(&self) -> Reading {
        Reading {
            serial: self.serial,
            total: self.total,
        }
    }

    pub(crate) fn since(&self, start: Reading) -> Total {
        let mut delta = self.total.since(start.total);
        // Prices can be cumulative quotes. Partial readings, however, belong
        // to their own turns and must not taint every subsequent round.
        let mut turns = Total::default();
        let mut count = 0u64;
        for row in self
            .turns
            .iter()
            .rev()
            .take_while(|t| t.number > start.serial)
        {
            turns.add(row.total);
            count += 1;
        }
        delta.partial = turns.partial
            || delta.tokens.is_none()
            || count != self.serial.saturating_sub(start.serial)
            || delta.tokens != turns.tokens;
        delta.usd_micros = delta.usd_micros.or(turns.usd_micros);
        delta.credit_micros = delta.credit_micros.or(turns.credit_micros);
        delta.api_equivalent_micros = delta.api_equivalent_micros.or(turns.api_equivalent_micros);
        delta
    }

    pub fn is_empty(&self) -> bool {
        self.serial == 0 && self.context.is_none() && self.total == Total::default()
    }
    pub fn start_connection(&mut self, resuming: bool) {
        self.epoch = self.epoch.saturating_add(1);
        if !resuming {
            self.quote = (None, None);
            self.context = None;
        }
    }
    pub fn record(&mut self, update: Update, primary: &str, label: &str) {
        let (key, agent, total) = match update {
            Update::Turn { key, agent, total } => (key, agent, total),
            Update::Context(context) => {
                self.context = context;
                return;
            }
            Update::Quote { usd, credits } => {
                let adjust =
                    |sum: &mut Option<u64>, previous: Option<u64>, current: Option<u64>| {
                        if let Some(current) = current {
                            *sum = Some(
                                sum.unwrap_or(0)
                                    .saturating_sub(previous.unwrap_or(0))
                                    .saturating_add(current),
                            );
                        }
                    };
                let previous = self.quote;
                let series = self.agent_total(primary);
                series.subscription = true;
                adjust(&mut series.usd_micros, previous.0, usd);
                adjust(&mut series.credit_micros, previous.1, credits);
                adjust(&mut self.total.usd_micros, self.quote.0, usd);
                adjust(&mut self.total.credit_micros, self.quote.1, credits);
                self.total.subscription = true;
                self.quote = (usd.or(self.quote.0), credits.or(self.quote.1));
                return;
            }
        };
        self.total.add(total);
        let agent = agent.as_deref().unwrap_or(primary);
        self.agent_total(agent).add(total);
        if let Some(row) = self
            .turns
            .iter_mut()
            .rev()
            .find(|row| row.epoch == self.epoch && row.key == key)
        {
            row.total.add(total);
            return;
        }
        if self.turns.len() >= 100 {
            self.turns.pop_front();
        }
        self.serial = self.serial.saturating_add(1);
        self.turns.push_back(Turn {
            epoch: self.epoch,
            key,
            number: self.serial,
            label: label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(85)
                .collect(),
            agent: agent.to_owned(),
            time: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_millis() as u64),
            total,
        });
    }

    fn agent_total(&mut self, agent: &str) -> &mut Total {
        if let Some(index) = self.agents.iter().position(|(name, _)| name == agent) {
            return &mut self.agents[index].1;
        }
        if self.agents.len() <= 128 {
            let name = if self.agents.len() == 128 {
                "Outros agentes"
            } else {
                agent
            };
            self.agents.push((name.to_owned(), Total::default()));
        }
        &mut self.agents.last_mut().unwrap().1
    }
}

pub enum Update {
    Context(Option<(u64, u64)>),
    Quote {
        usd: Option<u64>,
        credits: Option<u64>,
    },
    Turn {
        key: String,
        agent: Option<String>,
        total: Total,
    },
}

fn micros(value: &Value) -> Option<u64> {
    let amount = value.as_f64()?;
    (amount.is_finite() && (0. ..=1_000_000_000.).contains(&amount))
        .then_some((amount * 1_000_000.).round() as u64)
}

#[derive(Default)]
pub struct Claude {
    pub subscription: bool,
    pub resumes_existing: bool,
    snapshot: Option<(String, Total)>,
    results: VecDeque<String>,
    sequence: u64,
    context: Option<ClaudeContext>,
}

struct ClaudeContext {
    model: String,
    input: Option<u64>,
    window: Option<u64>,
}

impl ClaudeContext {
    fn reading(&self) -> Update {
        Update::Context(self.input.zip(self.window))
    }
}

impl Claude {
    pub fn assistant_context(&mut self, message: &Value) -> Option<Update> {
        let model = message["model"]
            .as_str()
            .filter(|model| !model.is_empty() && *model != "<synthetic>" && model.len() <= 256)?;
        // Claude's status line measures the latest input, including cached tokens.
        let usage = &message["usage"];
        let input = usage["input_tokens"]
            .as_u64()?
            .saturating_add(usage["cache_read_input_tokens"].as_u64().unwrap_or(0))
            .saturating_add(usage["cache_creation_input_tokens"].as_u64().unwrap_or(0));
        let window = self
            .context
            .as_ref()
            .filter(|context| context.model == model)
            .and_then(|context| context.window);
        let context = self.context.insert(ClaudeContext {
            model: model.to_owned(),
            input: Some(input),
            window,
        });
        Some(context.reading())
    }

    pub fn result_context(&mut self, result: &Value) -> Option<Update> {
        let context = self.context.as_mut()?;
        let input = context.input.take()?;
        let window = result["modelUsage"][context.model.as_str()]["contextWindow"]
            .as_u64()
            .filter(|size| *size > 0)?;
        context.window = Some(window);
        Some(Update::Context(Some((input, window))))
    }

    pub fn compacted_context(&mut self, used: Option<u64>) -> Update {
        let mut reading = None;
        if let Some(context) = &mut self.context {
            context.input = None;
            reading = used.zip(context.window);
        }
        Update::Context(reading)
    }

    pub fn result(&mut self, value: &Value) -> Option<Update> {
        let result_id = value["uuid"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 160);
        if result_id.is_some_and(|id| self.results.iter().any(|old| old == id)) {
            return None;
        }
        let usage = &value["usage"];
        let session = value["session_id"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(160)
            .collect::<String>();
        let models = value["modelUsage"]
            .as_object()
            .filter(|map| !map.is_empty());
        let snapshot = Total {
            tokens: models.and_then(|models| {
                models.values().try_fold(Tokens::default(), |sum, model| {
                    Some(sum.add(Tokens::claude(model, true)?))
                })
            }),
            searches: models.map_or(0, |models| {
                models.values().fold(0u64, |sum, model| {
                    sum.saturating_add(model["webSearchRequests"].as_u64().unwrap_or(0))
                })
            }),
            usd_micros: micros(&value["total_cost_usd"]).filter(|_| {
                models.is_none_or(|models| models.values().all(|m| m["costBasis"] != "unknown"))
            }),
            ..Total::default()
        };
        let previous = self
            .snapshot
            .as_ref()
            .filter(|(id, _)| id == &session)
            .map(|(_, sum)| *sum);
        if self.snapshot.is_some() && previous.is_none() {
            self.resumes_existing = false;
        }
        let previous = previous.unwrap_or_default();
        // A crash can emit a zeroed result even after the session spent tokens.
        let zeroed_after_failure = value["is_error"] == true
            && snapshot.tokens.is_none_or(|t| t.total() == 0)
            && snapshot.usd_micros.unwrap_or(0) == 0
            && usage["input_tokens"].as_u64().unwrap_or(0) == 0
            && usage["output_tokens"].as_u64().unwrap_or(0) == 0;
        if zeroed_after_failure {
            return None;
        }
        let single = Tokens::claude(usage, false);
        let model_delta = snapshot.tokens.and_then(|current| {
            if let Some(before) = previous.tokens {
                current.delta(before)
            } else {
                (!self.resumes_existing).then_some(current)
            }
        });
        let tokens = model_delta.or(single);
        let searches = if models.is_some() && (!self.resumes_existing || previous.tokens.is_some())
        {
            snapshot.searches.saturating_sub(previous.searches)
        } else {
            usage["server_tool_use"]["web_search_requests"]
                .as_u64()
                .unwrap_or(0)
        };
        let estimate = snapshot.usd_micros.and_then(|current| {
            if let Some(before) = previous.usd_micros {
                current.checked_sub(before)
            } else {
                (!self.resumes_existing).then_some(current)
            }
        });
        let accounted =
            if model_delta.is_some() || (previous.tokens.is_none() && snapshot.tokens.is_some()) {
                snapshot.tokens
            } else if let Some(usage) = single {
                previous
                    .tokens
                    .map(|old| old.add(usage))
                    .or_else(|| (!self.resumes_existing).then_some(usage))
            } else {
                previous.tokens
            };
        self.snapshot = Some((
            session,
            Total {
                tokens: accounted,
                searches: if models.is_some() {
                    snapshot.searches.max(previous.searches)
                } else {
                    previous.searches.saturating_add(searches)
                },
                usd_micros: snapshot.usd_micros.max(previous.usd_micros),
                ..Total::default()
            },
        ));
        if let Some(id) = result_id {
            if self.results.len() == 128 {
                self.results.pop_front();
            }
            self.results.push_back(id.to_owned());
        }
        if tokens.is_none() && searches == 0 && estimate.is_none() {
            return None;
        }
        self.sequence = self.sequence.saturating_add(1);
        Some(Update::Turn {
            key: self.sequence.to_string(),
            agent: None,
            total: Total {
                tokens,
                searches,
                usd_micros: estimate.filter(|_| !self.subscription),
                api_equivalent_micros: estimate.filter(|_| self.subscription),
                subscription: self.subscription,
                partial: tokens.is_none() || estimate.is_none(),
                ..Total::default()
            },
        })
    }
}

#[derive(Default)]
pub struct Codex {
    baselines: HashMap<String, Tokens>,
    searches: VecDeque<(String, String)>,
    pub account_api: bool,
    pub subscription: bool,
    pub resumed_thread: Option<String>,
}
impl Codex {
    pub fn context(params: &Value) -> Update {
        let usage = &params["tokenUsage"];
        let used = usage["last"]["totalTokens"].as_u64();
        let window = usage["modelContextWindow"]
            .as_u64()
            .filter(|size| *size > 0);
        Update::Context(used.zip(window))
    }

    pub fn observe(
        &mut self,
        method: &str,
        params: &Value,
        agent: Option<&str>,
        pricing_model: Option<&str>,
    ) -> Option<Update> {
        let thread = params["threadId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 160)?;
        let turn = params["turnId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 160)?;
        let (tokens, searches) = match method {
            "thread/tokenUsage/updated" => {
                let current = Tokens::codex(&params["tokenUsage"]["total"])?;
                if !self.baselines.contains_key(thread) && self.baselines.len() >= 256 {
                    return None;
                }
                let delta = if let Some(before) = self.baselines.get(thread) {
                    current.delta(*before)
                } else if self.resumed_thread.as_deref() == Some(thread) {
                    Tokens::codex(&params["tokenUsage"]["last"])
                } else {
                    Some(current)
                };
                self.baselines.insert(thread.to_owned(), current);
                let delta = delta?;
                if delta.total() == 0 {
                    return None;
                }
                (Some(delta), 0)
            }
            "item/completed" if params["item"]["type"] == "webSearch" => {
                let id = params["item"]["id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 160)?;
                if self
                    .searches
                    .iter()
                    .any(|(scope, search)| scope == thread && search == id)
                {
                    return None;
                }
                if self.searches.len() >= 1024 {
                    self.searches.pop_front();
                }
                self.searches.push_back((thread.to_owned(), id.to_owned()));
                (None, 1)
            }
            _ => return None,
        };
        let price = pricing_model
            .filter(|_| self.account_api)
            .and_then(codex_rates);
        let usd_micros = tokens.zip(price).and_then(|(t, rates)| {
            // The CLI does not include the cache write TTL in tokenUsage.
            (t.cache_write == 0 && t.input.saturating_add(t.cache_read) <= 200_000).then(|| {
                (t.input as f64 * rates.0
                    + t.cache_read as f64 * rates.1
                    + t.output as f64 * rates.2)
                    .round() as u64
            })
        });
        Some(Update::Turn {
            key: format!("{thread}/{turn}"),
            agent: agent.map(str::to_owned),
            total: Total {
                tokens,
                searches,
                usd_micros,
                subscription: self.subscription,
                partial: !self.subscription && usd_micros.is_none(),
                ..Total::default()
            },
        })
    }
}

// List prices in USD per million tokens, Standard speed, short context.
// https://developers.openai.com/api/docs/pricing
fn codex_rates(model: &str) -> Option<(f64, f64, f64)> {
    match model {
        "gpt-6.2-astra" => Some((8., 0.40, 40.)),
        "gpt-6-astra" => Some((10., 1., 50.)),
        "gpt-6.2-sol" | "gpt-6.1-sol" => Some((2., 0.10, 10.)),
        _ => None,
    }
}

#[derive(Default)]
pub struct Acp {
    usd: Option<u64>,
    credits: Option<u64>,
}
impl Acp {
    pub fn observe(&mut self, turn: Option<u64>, update: &Value) -> Vec<Update> {
        if update["sessionUpdate"] != "usage_update" {
            return Vec::new();
        }
        let mut events = Vec::new();
        if let (Some(used), Some(size)) = (update["used"].as_u64(), update["size"].as_u64())
            && size > 0
        {
            events.push(Update::Context(Some((used, size))));
        }
        if let Some(turn) = turn
            && let Some(amount) = micros(&update["cost"]["amount"])
        {
            let (currency, slot) = match update["cost"]["currency"].as_str() {
                Some("USD") => (true, &mut self.usd),
                Some("credits") => (false, &mut self.credits),
                _ => return events,
            };
            if let Some(delta) = amount.checked_sub(slot.unwrap_or(0)) {
                if delta != 0 || slot.is_none() {
                    events.push(Update::Turn {
                        key: turn.to_string(),
                        agent: None,
                        total: Total {
                            usd_micros: currency.then_some(delta),
                            credit_micros: (!currency).then_some(delta),
                            ..Total::default()
                        },
                    });
                }
                *slot = Some(amount);
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn incomplete_old_round_does_not_hide_the_new_turn_or_invent_a_price() {
        let mut ledger = Ledger::default();
        let record = |key: &str, partial, price| Update::Turn {
            key: key.into(),
            agent: None,
            total: Total {
                tokens: Some(Tokens {
                    input: 42,
                    ..Default::default()
                }),
                usd_micros: price,
                partial,
                ..Default::default()
            },
        };
        ledger.record(record("old", true, Some(7)), "codex", "antes");
        let start = ledger.reading();
        ledger.record(record("new", false, None), "codex", "depois");
        let delta = ledger.since(start);
        assert_eq!(delta.usd_micros, None);
        assert!(!delta.partial);
        assert_eq!(delta.tokens.unwrap().input, 42);
        ledger.record(record("new", true, Some(0)), "codex", "complemento");
        assert!(ledger.since(start).partial);
        assert_eq!(ledger.since(start).usd_micros, Some(0));
    }

    #[test]
    fn resumed_role_measures_only_this_round_and_handles_missing_readings() {
        let old = Total {
            tokens: Some(Tokens {
                input: 140,
                output: 10,
                ..Default::default()
            }),
            usd_micros: Some(30),
            searches: 2,
            ..Default::default()
        };
        let turn = Total {
            tokens: Some(Tokens {
                input: 55,
                output: 12,
                ..Default::default()
            }),
            usd_micros: Some(10),
            searches: 1,
            ..Default::default()
        };
        let mut now = old;
        now.add(turn);
        assert_eq!(now.since(old), turn);
        for current in [old, turn, Total::default()] {
            assert_eq!(current.since(old).tokens, None);
            assert!(current.since(old).partial);
        }
    }

    #[test]
    fn codex_counts_cumulative_updates_and_search_items_once() {
        let mut meter = Codex {
            account_api: true,
            ..Codex::default()
        };
        let mut ledger = Ledger::default();
        let snapshot = |turn: &str, input, read, output| {
            json!({
                "threadId":"thread", "turnId":turn, "tokenUsage":{"total":{
                    "inputTokens": input, "cachedInputTokens":read, "outputTokens":output
                }}
            })
        };
        for (event, label) in [
            (snapshot("first", 12000, 2000, 500), "Primeiro"),
            (snapshot("first", 12000, 2000, 500), "Primeiro"),
            (snapshot("second", 14000, 2200, 550), "Segundo"),
        ] {
            if let Some(update) = meter.observe(
                "thread/tokenUsage/updated",
                &event,
                None,
                Some("gpt-6.2-sol"),
            ) {
                ledger.record(update, "Codex", label);
            }
        }
        let search =
            json!({"threadId":"thread","turnId":"second","item":{"type":"webSearch","id":"busca"}});
        for _ in 0..2 {
            if let Some(update) =
                meter.observe("item/completed", &search, None, Some("gpt-6.2-sol"))
            {
                ledger.record(update, "Codex", "Segundo");
            }
        }
        assert_eq!(ledger.turns.len(), 2);
        assert_eq!(ledger.turns[0].total.tokens.unwrap().total(), 12500);
        assert_eq!(ledger.turns[0].total.usd_micros, Some(25200));
        assert_eq!(ledger.turns[1].total.tokens.unwrap().total(), 2050);
        assert_eq!(ledger.turns[1].total.searches, 1);
        assert!(ledger.turns[1].total.partial);
        assert_eq!(ledger.total.tokens.unwrap().total(), 14550);
    }

    #[test]
    fn claude_uses_the_whole_tree_snapshot_without_recounting_prior_turns() {
        let mut meter = Claude::default();
        let result = |uuid, input, cache, output, cost| {
            json!({
                "uuid":uuid,"session_id":"a",
                "total_cost_usd":cost,"usage":{"input_tokens":1,"output_tokens":1},
                "modelUsage":{"sonnet":{"inputTokens":input,"cacheReadInputTokens":cache,"outputTokens":output}}
            })
        };
        let first = result("one", 60, 30, 10, 0.001);
        let mut ledger = Ledger::default();
        ledger.record(meter.result(&first).unwrap(), "Claude", "Início");
        assert!(meter.result(&first).is_none());
        let second = result("two", 85, 50, 15, 0.003);
        ledger.record(meter.result(&second).unwrap(), "Claude", "Continuar");
        assert_eq!(ledger.turns[0].total.tokens.unwrap().total(), 100);
        assert_eq!(ledger.turns[1].total.tokens.unwrap().total(), 50);
        assert_eq!(ledger.total.usd_micros, Some(3000));
        let restored: Ledger =
            serde_json::from_str(&serde_json::to_string(&ledger).unwrap()).unwrap();
        assert_eq!(restored.total, ledger.total);

        let mut resumed = Claude {
            resumes_existing: true,
            ..Claude::default()
        };
        let Update::Turn { total, .. } = resumed.result(&first).unwrap() else {
            panic!()
        };
        assert_eq!(total.tokens.unwrap().total(), 2);
        assert_eq!(total.usd_micros, None);
    }

    #[test]
    fn claude_preserves_the_baseline_across_incomplete_results() {
        let mut meter = Claude::default();
        let mut ledger = Ledger::default();
        for frame in [
            json!({"uuid":"a","session_id":"s","total_cost_usd":0.01,
                "modelUsage":{"model":{"inputTokens":80,"outputTokens":20}}}),
            json!({"uuid":"b","session_id":"s","usage":{"input_tokens":12,"output_tokens":3}}),
            json!({"uuid":"c","session_id":"s","total_cost_usd":0.03,
                "modelUsage":{"model":{"inputTokens":130,"outputTokens":35}}}),
        ] {
            ledger.record(meter.result(&frame).unwrap(), "Claude", "");
        }
        assert_eq!(ledger.total.tokens.unwrap().total(), 165);
        assert_eq!(ledger.total.usd_micros, Some(30_000));
        assert!(ledger.total.partial);
    }

    #[test]
    fn claude_subscription_estimates_are_separate_from_metered_costs() {
        let mut meter = Claude {
            subscription: true,
            ..Claude::default()
        };
        let mut ledger = Ledger::default();
        let result = |uid, input, amount, basis| {
            json!({
                "uuid":uid, "session_id":"s", "total_cost_usd":amount,
                "modelUsage":{"sonnet":{"inputTokens":input,"outputTokens":10,"costBasis":basis}}
            })
        };
        for frame in [
            result("a", 80, 0.01, "list"),
            result("b", 130, 0.03, "list"),
            result("c", 160, 0.03, "unknown"),
        ] {
            ledger.record(meter.result(&frame).unwrap(), "Claude", "Revisar");
        }
        assert_eq!(ledger.total.api_equivalent_micros, Some(30_000));
        assert_eq!(ledger.total.usd_micros, None);
        assert_eq!(ledger.turns[1].total.api_equivalent_micros, Some(20_000));
        assert_eq!(ledger.turns[2].total.api_equivalent_micros, None);
        assert!(ledger.total.partial);

        ledger.total.add(Total {
            usd_micros: Some(1_000),
            ..Total::default()
        });
        let restored: Ledger = serde_json::from_value(json!(ledger)).unwrap();
        assert_eq!(restored.total.usd_micros, Some(1_000));
        assert_eq!(restored.total.api_equivalent_micros, Some(30_000));
        assert_eq!(restored.agents[0].1.api_equivalent_micros, Some(30_000));
    }

    #[test]
    fn subscription_estimates_start_at_the_first_known_baseline_after_resume() {
        let mut meter = Claude {
            subscription: true,
            resumes_existing: true,
            ..Claude::default()
        };
        let mut ledger = Ledger::default();
        for (cost, input) in [(1.0, 100), (1.1, 120)] {
            let frame = json!({
                "session_id":"s", "total_cost_usd":cost,
                "usage":{"input_tokens":20,"output_tokens":5},
                "modelUsage":{"sonnet":{"inputTokens":input,"outputTokens":10}}
            });
            ledger.record(meter.result(&frame).unwrap(), "Claude", "Continuar");
        }
        assert_eq!(ledger.turns[0].total.api_equivalent_micros, None);
        assert_eq!(ledger.total.api_equivalent_micros, Some(100_000));
    }

    #[test]
    fn provider_estimates_are_snapshots_and_survive_reconnection() {
        let mut ledger = Ledger::default();
        for credits in [5_000_000, 7_000_000, 7_000_000, 6_000_000] {
            ledger.record(
                Update::Quote {
                    usd: None,
                    credits: Some(credits),
                },
                "Codex",
                "",
            );
        }
        assert_eq!(ledger.total.credit_micros, Some(6_000_000));
        assert!(ledger.turns.is_empty());
        ledger.start_connection(false);
        assert!(!ledger.is_empty());
        ledger.record(
            Update::Quote {
                usd: None,
                credits: Some(1_000_000),
            },
            "Codex",
            "",
        );
        assert_eq!(ledger.total.credit_micros, Some(7_000_000));
        assert_eq!(ledger.agents[0].1.credit_micros, Some(7_000_000));
    }

    #[test]
    fn acp_context_is_not_counted_as_consumed_tokens() {
        let mut meter = Acp::default();
        let mut ledger = Ledger::default();
        for cost in [0.01, 0.03] {
            let update = json!({"sessionUpdate":"usage_update","used":15000,"size":200000,
                "cost":{"amount":cost,"currency":"USD"}});
            for event in meter.observe(Some(1), &update) {
                ledger.record(event, "ACP", "Primeiro");
            }
        }
        assert_eq!(ledger.context, Some((15000, 200000)));
        assert_eq!(ledger.total.tokens, None);
        assert_eq!(ledger.total.usd_micros, Some(30000));
        let outside_turn = json!({"sessionUpdate":"usage_update","used":6000,"size":200000});
        for event in meter.observe(None, &outside_turn) {
            ledger.record(event, "ACP", "");
        }
        assert_eq!(ledger.context, Some((6000, 200000)));
        assert_eq!(ledger.turns.len(), 1);
    }
}
