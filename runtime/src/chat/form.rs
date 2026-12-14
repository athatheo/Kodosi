use std::ops::RangeInclusive;

use serde_json::{Map, Value, json};

use super::{
    ChatAnswer, ChatOption, ChatPerson, ChatQuestion, MOST_OPTIONS, MOST_QUESTIONS, MOST_TARGET,
    agent::text,
    state::{Chat, start_of},
};

// Keep the displayed labels and the provider's actual values together for
// the life of the question. The clients answer with the labels they saw.
pub(super) struct Form(Vec<Field>);

struct Field {
    name: String,
    optional: bool,
    other: Option<String>,
    kind: Kind,
}

enum Kind {
    Text(RangeInclusive<usize>),
    Number {
        integer: bool,
        range: RangeInclusive<f64>,
    },
    Choice {
        multiple: bool,
        count: RangeInclusive<usize>,
        options: Vec<(String, Value)>,
    },
}

impl Form {
    pub(super) fn copilot(request: &Value) -> Option<(Vec<ChatQuestion>, Self)> {
        Self::read(request, false)
    }

    pub(super) fn antigravity(request: &Value) -> Option<(Vec<ChatQuestion>, Self)> {
        Self::read(request, true)
    }

    fn read(request: &Value, numbered: bool) -> Option<(Vec<ChatQuestion>, Self)> {
        if request.get("mode").is_some_and(|mode| mode != "form") || request.get("url").is_some() {
            return None;
        }
        let schema = request.get("requestedSchema")?;
        let properties = schema.get("properties")?.as_object()?;
        if properties.is_empty() || properties.len() > MOST_QUESTIONS * 2 {
            return None;
        }
        let mut keys = properties.keys().collect::<Vec<_>>();
        if numbered {
            // Antigravity pairs q1 with q1_other and orders q10 after q2.
            keys.retain(|key| {
                key.strip_suffix("_other")
                    .is_none_or(|base| !properties.contains_key(base))
            });
            keys.sort_by_key(|key| {
                key.trim_start_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u64>()
                    .unwrap_or(u64::MAX)
            });
        }
        if keys.is_empty() || keys.len() > MOST_QUESTIONS {
            return None;
        }
        let mut required = Vec::new();
        if let Some(names) = schema.get("required") {
            for name in names.as_array()? {
                let name = name.as_str()?;
                if !keys.iter().any(|key| *key == name) || required.contains(&name) {
                    return None;
                }
                required.push(name);
            }
        }
        let mut fields = Vec::new();
        let mut questions = Vec::new();
        let message = text(request, "message").trim();
        for &name in &keys {
            let optional = !required.contains(&name.as_str());
            let schema = &properties[name];
            let kind = Kind::read(schema)?;
            let mut options = Vec::new();
            let multiple = match &kind {
                Kind::Choice {
                    options: choices,
                    multiple,
                    ..
                } => {
                    options = choices
                        .iter()
                        .map(|(label, _)| ChatOption {
                            label: label.clone(),
                            description: String::new(),
                        })
                        .collect();
                    *multiple
                }
                Kind::Text(_) | Kind::Number { .. } => false,
            };
            let other = numbered
                .then(|| format!("{name}_other"))
                .filter(|key| properties.contains_key(key));
            if let Some(key) = &other
                && (options.is_empty() || properties[key]["type"] != "string")
            {
                return None;
            }
            let title = text(schema, "title").trim();
            let about = text(schema, "description").trim();
            let question = if !numbered && keys.len() == 1 && !message.is_empty() {
                message
            } else if numbered && !title.is_empty() {
                title
            } else {
                [about, title, message, name]
                    .into_iter()
                    .find(|s| !s.is_empty())?
            };
            let header = if keys.len() > 1 && questions.is_empty() && message != question {
                message
            } else if title != question {
                title
            } else {
                ""
            };
            questions.push(ChatQuestion {
                header: start_of(header, MOST_TARGET).to_owned(),
                question: start_of(question, MOST_TARGET * 2).to_owned(),
                options,
                multiple,
                optional,
            });
            fields.push(Field {
                name: name.clone(),
                optional,
                kind,
                other,
            });
        }
        Some((questions, Self(fields)))
    }

    pub(super) fn decision(
        &self,
        chat: &mut Chat,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<Value> {
        let mut content = Map::new();
        match answer {
            ChatAnswer::Deny { text: None } => return Some(json!({"action":"decline"})),
            ChatAnswer::Deny { text: Some(words) } => {
                if let [field] = self.0.as_slice()
                    && field.takes_text(words)
                {
                    field.answer(std::slice::from_ref(words), &mut content)?;
                } else {
                    chat.queue_prompt(words.trim(), by.cloned())?;
                    return Some(json!({"action":"decline"}));
                }
            }
            ChatAnswer::Answers { answers } if answers.len() == self.0.len() => {
                for (field, given) in self.0.iter().zip(answers) {
                    field.answer(given, &mut content)?;
                }
            }
            _ => return None,
        }
        Some(json!({"action":"accept","content":content}))
    }

    pub(super) fn labels(&self, content: &Value) -> Vec<String> {
        self.0.iter().map(|field| field.shown(content)).collect()
    }
}

impl Kind {
    fn read(schema: &Value) -> Option<Self> {
        let multiple = text(schema, "type") == "array";
        let shape = if multiple {
            schema.get("items")?
        } else {
            schema
        };
        let choices = shape
            .get("enum")
            .or_else(|| shape.get("oneOf"))
            .or_else(|| shape.get("anyOf"));
        if let Some(choices) = choices {
            let choices = choices.as_array()?;
            if choices.is_empty() || choices.len() > MOST_OPTIONS {
                return None;
            }
            let mut options = Vec::with_capacity(choices.len());
            for (index, choice) in choices.iter().enumerate() {
                let value = choice.get("const").unwrap_or(choice);
                let label = choice
                    .get("title")
                    .and_then(Value::as_str)
                    .or_else(|| shape["enumNames"].get(index)?.as_str())
                    .or_else(|| value.as_str())?
                    .trim();
                if label.is_empty()
                    || label.len() > MOST_TARGET
                    || !(value.is_string() || value.is_number() || value.is_boolean())
                    || options
                        .iter()
                        .any(|(name, id)| name == label || id == value)
                {
                    return None;
                }
                options.push((label.to_owned(), value.clone()));
            }
            let count = if multiple {
                let count = size_range(schema, "minItems", "maxItems");
                if count.is_empty() || *count.start() > options.len() || *count.end() == 0 {
                    return None;
                }
                count
            } else {
                1..=1
            };
            return Some(Self::Choice {
                multiple,
                count,
                options,
            });
        }
        match text(schema, "type") {
            "string" => {
                let length = size_range(schema, "minLength", "maxLength");
                (!length.is_empty() && *length.end() > 0).then_some(Self::Text(length))
            }
            kind @ ("integer" | "number") => {
                let lower = schema["minimum"].as_f64().unwrap_or(f64::NEG_INFINITY);
                let upper = schema["maximum"].as_f64().unwrap_or(f64::INFINITY);
                (lower <= upper).then_some(Self::Number {
                    integer: kind == "integer",
                    range: lower..=upper,
                })
            }
            "boolean" => Some(Self::Choice {
                multiple: false,
                count: 1..=1,
                options: vec![
                    (text!("Yes").to_string(), Value::Bool(true)),
                    (text!("No").to_string(), Value::Bool(false)),
                ],
            }),
            _ => None,
        }
    }
}

fn size_range(schema: &Value, minimum: &str, maximum: &str) -> RangeInclusive<usize> {
    let size = |key: &str| usize::try_from(schema[key].as_u64()?).ok();
    size(minimum).unwrap_or(0)..=size(maximum).unwrap_or(usize::MAX)
}

impl Field {
    fn takes_text(&self, words: &str) -> bool {
        match &self.kind {
            Kind::Choice { options, .. } => {
                (self.optional && self.other.is_some())
                    || options.iter().any(|(label, _)| label == words.trim())
            }
            Kind::Text(_) | Kind::Number { .. } => true,
        }
    }

    fn answer(&self, given: &[String], content: &mut Map<String, Value>) -> Option<()> {
        if self.optional && given.iter().all(|word| word.trim().is_empty()) {
            return Some(());
        }
        let first = given.first()?.trim();
        if first.is_empty()
            || given.len() > 1 && !matches!(self.kind, Kind::Choice { multiple: true, .. })
        {
            return None;
        }
        let value = match &self.kind {
            Kind::Text(length) => {
                if !length.contains(&first.chars().count()) {
                    return None;
                }
                Value::String(first.to_owned())
            }
            Kind::Number { integer, range } => {
                let value = if *integer {
                    serde_json::Number::from(first.parse::<i64>().ok()?)
                } else {
                    serde_json::Number::from_f64(first.parse().ok()?)?
                };
                if !range.contains(&value.as_f64()?) {
                    return None;
                }
                Value::Number(value)
            }
            Kind::Choice {
                multiple,
                count,
                options,
            } => {
                let mut values = Vec::new();
                if !count.contains(&given.len()) || given.len() > options.len() {
                    return None;
                }
                for label in given {
                    let label = label.trim();
                    let Some((_, value)) = options.iter().find(|(name, _)| name == label) else {
                        if given.len() != 1 || !self.optional {
                            return None;
                        }
                        content.insert(self.other.clone()?, Value::String(label.to_owned()));
                        return Some(());
                    };
                    if values.contains(value) {
                        return None;
                    }
                    values.push(value.clone());
                }
                if *multiple {
                    Value::Array(values)
                } else {
                    values.pop()?
                }
            }
        };
        content.insert(self.name.clone(), value);
        Some(())
    }

    fn shown(&self, content: &Value) -> String {
        let mut labels = Vec::new();
        let given = &content[&self.name];
        for value in given
            .as_array()
            .map_or(std::slice::from_ref(given), Vec::as_slice)
        {
            if let Kind::Choice { options, .. } = &self.kind
                && let Some((label, _)) = options.iter().find(|(_, id)| id == value)
            {
                labels.push(label.clone());
            } else if let Some(words) = value.as_str() {
                labels.push(start_of(words, MOST_TARGET).to_owned());
            } else if value.is_number() {
                labels.push(value.to_string());
            }
        }
        if let Some(words) = self.other.as_ref().and_then(|key| content[key].as_str()) {
            labels.push(start_of(words, MOST_TARGET).to_owned());
        }
        labels.join(", ")
    }
}
