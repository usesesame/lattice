use super::{Gate, Monitor};
use std::collections::HashMap;
use std::time::Duration;
use zbus::blocking::{Connection, MessageIterator, connection::Builder};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const LOGIN: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const PATH: &str = "/org/freedesktop/login1";
const SESSION: &str = "org.freedesktop.login1.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

pub(super) struct Listener {
    connection: Option<Connection>,
    listener: Option<std::thread::JoinHandle<()>>,
}

impl Monitor {
    pub fn system() -> zbus::Result<Self> {
        Self::connect(Builder::system()?)
    }

    fn connect(builder: Builder<'_>) -> zbus::Result<Self> {
        let conn = builder.method_timeout(Duration::from_secs(3)).build()?;
        let messages = MessageIterator::from(&conn);
        let mut source = Source::subscribe(&conn)?;
        let gate = Gate::new();
        if source.blocked() {
            gate.publish(true);
        }
        let worker = gate.clone();
        let listener = std::thread::Builder::new()
            .name("lattice-session".into())
            .spawn(move || {
                for message in messages {
                    let Ok(message) = message else { break };
                    match source.change(&message) {
                        Ok(true) => worker.publish(source.blocked()),
                        Ok(false) => {}
                        Err(_) => break,
                    }
                }
                worker.close();
            })?;
        Ok(Self {
            gate,
            listener: Some(Listener {
                connection: Some(conn),
                listener: Some(listener),
            }),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(conn) = self.connection.take() {
            let _ = conn.close();
        }
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

struct Source {
    owner: String,
    path: OwnedObjectPath,
    sleeping: bool,
    active: bool,
    locked: bool,
    requested: bool,
}

impl Source {
    fn blocked(&self) -> bool {
        self.sleeping || !self.active || self.locked || self.requested
    }

    fn subscribe(conn: &Connection) -> zbus::Result<Self> {
        let bus = |method: &str, arg: &str| {
            conn.call_method(Some(BUS), BUS_PATH, Some(BUS), method, &(arg,))
        };
        bus(
            "AddMatch",
            &format!(
                "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{LOGIN}'"
            ),
        )?;
        let owner: String = bus("GetNameOwner", LOGIN)?.body().deserialize()?;
        bus(
            "AddMatch",
            &format!("type='signal',sender='{owner}',path_namespace='{PATH}'"),
        )?;
        let path: OwnedObjectPath = conn
            .call_method(
                Some(owner.as_str()),
                PATH,
                Some(MANAGER),
                "GetSessionByPID",
                &(std::process::id(),),
            )?
            .body()
            .deserialize()?;
        if !path
            .as_str()
            .starts_with("/org/freedesktop/login1/session/")
        {
            return Err(zbus::Error::Failure("invalid session path".into()));
        }
        let property = |object: &str, interface: &str, key: &str| -> zbus::Result<bool> {
            let v: OwnedValue = conn
                .call_method(
                    Some(owner.as_str()),
                    object,
                    Some(PROPERTIES),
                    "Get",
                    &(interface, key),
                )?
                .body()
                .deserialize()?;
            Ok(bool::try_from(v)?)
        };
        Ok(Self {
            sleeping: property(PATH, MANAGER, "PreparingForSleep")?,
            active: property(&path, SESSION, "Active")?,
            requested: false,
            locked: property(&path, SESSION, "LockedHint")?,
            owner,
            path,
        })
    }

    fn change(&mut self, message: &zbus::Message) -> zbus::Result<bool> {
        let header = message.header();
        if header.message_type() != zbus::message::Type::Signal {
            return Ok(false);
        }
        let (Some(sender), Some(path), Some(interface), Some(member)) = (
            header.sender(),
            header.path(),
            header.interface(),
            header.member(),
        ) else {
            return Ok(false);
        };
        let body = message.body();
        let event = (path.as_str(), interface.as_str(), member.as_str());
        if sender.as_str() == BUS && event == (BUS_PATH, BUS, "NameOwnerChanged") {
            let (name, _, next): (&str, &str, &str) = body.deserialize()?;
            if name == LOGIN && next != self.owner {
                return Err(zbus::Error::Failure("session manager changed".into()));
            }
        }
        if sender.as_str() != self.owner {
            return Ok(false);
        }
        match event {
            (PATH, MANAGER, "PrepareForSleep") => self.sleeping = body.deserialize::<bool>()?,
            (PATH, MANAGER, "SessionRemoved") => {
                let (_, removed): (&str, OwnedObjectPath) = body.deserialize()?;
                if self.path == removed {
                    return Err(zbus::Error::Failure("session removed".into()));
                }
                return Ok(false);
            }
            (p, SESSION, action @ ("Lock" | "Unlock")) if p == self.path.as_str() => {
                if !body.is_empty() {
                    return Err(zbus::Error::Failure("unexpected session payload".into()));
                }
                let request = action == "Lock";
                if !request && !self.requested {
                    return Ok(false);
                }
                self.requested = request && !self.locked;
            }
            (p, PROPERTIES, "PropertiesChanged") if p == self.path.as_str() => {
                let (interface, mut values, invalid): (&str, HashMap<&str, OwnedValue>, Vec<&str>) =
                    body.deserialize()?;
                if interface != SESSION {
                    return Ok(false);
                }
                if invalid
                    .iter()
                    .any(|k| matches!(*k, "Active" | "LockedHint"))
                {
                    return Err(zbus::Error::Failure("session state unavailable".into()));
                }
                let mut relevant = false;
                for (key, target) in [
                    ("Active", &mut self.active),
                    ("LockedHint", &mut self.locked),
                ] {
                    if let Some(value) = values.remove(key) {
                        let next = bool::try_from(value)?;
                        relevant |= next != *target;
                        *target = next;
                    }
                }
                if self.locked {
                    self.requested = false;
                }
                return Ok(relevant);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
