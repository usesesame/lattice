use super::{Anchor, Context, El, el};
use crate::platform::Key;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Choice<T> {
    value: T,
    label: String,
    disabled: bool,
}

impl<T> Choice<T> {
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

pub struct Picker<T> {
    id: String,
    label: String,
    choices: Vec<Choice<T>>,
    disabled: bool,
    open: bool,
    instance: u64,
    generation: u64,
}

pub struct PickerView<Msg> {
    pub trigger: El<Msg>,
    pub popup: Option<El<Msg>>,
}

#[derive(Clone, Copy, Debug)]
enum Intent {
    Open(usize),
    Dismiss,
    Choose(usize),
}

#[derive(Clone, Debug)]
pub struct PickerEvent {
    generation: u64,
    intent: Intent,
}

fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl<T: Clone + PartialEq> Picker<T> {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        choices: impl IntoIterator<Item = Choice<T>>,
    ) -> Self {
        let instance = next_generation();
        Self {
            instance,
            id: id.into(),
            label: label.into(),
            choices: choices.into_iter().collect(),
            disabled: false,
            open: false,
            generation: instance,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn dismiss(&mut self) {
        if self.open {
            self.open = false;
            self.generation = next_generation();
        }
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.open = false;
            self.generation = next_generation();
        }
    }

    fn option_id(&self, index: usize) -> String {
        format!("{}-option-{index}", self.id)
    }

    pub fn update<Msg>(&mut self, event: PickerEvent, cx: &mut Context<Msg>) -> Option<T> {
        if self.disabled || self.generation != event.generation {
            return None;
        }
        let enabled = |i: usize| self.choices.get(i).filter(|c| !c.disabled);
        let value = match event.intent {
            Intent::Open(i) if !self.open => {
                enabled(i)?;
                self.open = true;
                cx.focus(&self.option_id(i));
                None
            }
            Intent::Dismiss if self.open => {
                self.open = false;
                None
            }
            Intent::Choose(i) if self.open => {
                let choice = enabled(i)?;
                self.open = false;
                Some(choice.value.clone())
            }
            _ => return None,
        };
        self.generation = next_generation();
        value
    }

    pub fn view<Msg: Clone + 'static>(
        &self,
        selected: Option<&T>,
        message: impl Fn(PickerEvent) -> Msg,
    ) -> PickerView<Msg> {
        self.view_with(selected, message, |option, _| option)
    }

    pub fn view_with<Msg: Clone + 'static>(
        &self,
        selected: Option<&T>,
        message: impl Fn(PickerEvent) -> Msg,
        decorate: impl Fn(El<Msg>, &T) -> El<Msg>,
    ) -> PickerView<Msg> {
        let active = self.choices.iter().position(|c| Some(&c.value) == selected);
        let value = active.map_or("", |i| self.choices[i].label.as_str());
        let target = active
            .filter(|&i| !self.choices[i].disabled)
            .or_else(|| self.choices.iter().position(|c| !c.disabled));
        let list = format!("{}-list", self.id);
        let value_id = format!("{}-value", self.id);
        let event = |intent| {
            message(PickerEvent {
                generation: self.generation,
                intent,
            })
        };
        let mut trigger = el("button")
            .key(format!("picker-trigger-{}", self.instance))
            .id(&self.id)
            .attr("type", "button")
            .attr("role", "combobox")
            .attr("aria-label", &self.label)
            .attr("aria-valuetext", value)
            .attr("aria-describedby", &value_id)
            .attr("aria-haspopup", "listbox")
            .attr("aria-expanded", if self.open { "true" } else { "false" })
            .attr_if("aria-controls", &list, self.open)
            .attr_if("disabled", "", self.disabled || target.is_none())
            .child(el("span").id(&value_id).attr("dir", "auto").text(value));
        if let Some(i) = target.filter(|_| !self.disabled && !self.open) {
            let open = event(Intent::Open(i));
            trigger = trigger.on_click(open.clone()).on_key(move |key| {
                (matches!(key.key, Key::Up | Key::Down)
                    && !key.modifiers.ctrl
                    && !key.modifiers.logo
                    && !key.repeat)
                    .then(|| open.clone())
            });
        }
        let popup = self.open.then(|| {
            el("div")
                .key(format!("picker-{}", self.generation))
                .id(&list)
                .attr("role", "listbox")
                .attr("aria-label", &self.label)
                .overlay(Anchor::Element(self.id.clone()), event(Intent::Dismiss))
                .children(self.choices.iter().enumerate().map(|(i, c)| {
                    let option = el("button")
                        .id(&self.option_id(i))
                        .attr("type", "button")
                        .attr("role", "option")
                        .attr("tabindex", "-1")
                        .attr("aria-label", &c.label)
                        .attr(
                            "aria-selected",
                            if active == Some(i) { "true" } else { "false" },
                        )
                        .attr_if("disabled", "", c.disabled)
                        .on_click(event(Intent::Choose(i)))
                        .child(el("span").attr("dir", "auto").text(&c.label));
                    decorate(option, &c.value)
                }))
        });
        PickerView { trigger, popup }
    }
}
