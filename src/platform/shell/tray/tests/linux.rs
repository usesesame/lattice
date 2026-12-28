use super::*;
use std::collections::{BTreeMap, HashMap};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use zbus::Guid;
use zbus::blocking::{Connection, connection::Builder};
use zbus::zvariant::{DynamicType, OwnedValue, Value};

const MENU: &str = "com.canonical.dbusmenu";
const LABELS: [(i32, &str); 4] = [
    (1, "Open Sesame"),
    (2, "Quick access"),
    (3, "Lock vault"),
    (4, "Quit Sesame"),
];

type Properties = Vec<(i32, HashMap<String, OwnedValue>)>;

struct Bar {
    connection: Connection,
    _menu: Connection,
    actions: Receiver<TrayMenuAction>,
}

impl Bar {
    fn new() -> Self {
        let (menu_end, bar_end) = UnixStream::pair().unwrap();
        let (sent, actions) = mpsc::channel();
        let menu = LinuxDbusMenu {
            report: Arc::new(move |report| {
                if let TrayReport::Chosen(action) = report {
                    sent.send(action).unwrap();
                }
            }),
        };
        let serving = std::thread::spawn(move || {
            Builder::async_io_unix_stream(menu_end)
                .server(Guid::generate())
                .unwrap()
                .p2p()
                .serve_at("/MenuBar", menu)
                .unwrap()
                .build()
                .unwrap()
        });
        let connection = Builder::async_io_unix_stream(bar_end)
            .p2p()
            .build()
            .unwrap();
        Self {
            connection,
            _menu: serving.join().unwrap(),
            actions,
        }
    }

    fn call<B, R>(&self, method: &str, body: &B) -> zbus::Result<R>
    where
        B: zbus::export::serde::Serialize + DynamicType,
        R: zbus::export::serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        self.connection
            .call_method(None::<&str>, "/MenuBar", Some(MENU), method, body)?
            .body()
            .deserialize()
    }

    fn labels(&self, ids: &[i32], names: &[&str]) -> BTreeMap<i32, String> {
        let items: Properties = self.call("GetGroupProperties", &(ids, names)).unwrap();
        items
            .into_iter()
            .filter_map(|(id, mut item)| {
                Some((id, String::try_from(item.remove("label")?).unwrap()))
            })
            .collect()
    }

    fn next_action(&self) -> TrayMenuAction {
        self.actions.recv_timeout(Duration::from_secs(3)).unwrap()
    }
}

#[test]
fn a_bar_can_read_the_name_of_every_menu_item() {
    let bar = Bar::new();
    let expected: BTreeMap<_, _> = LABELS.map(|(id, label)| (id, label.to_owned())).into();
    assert_eq!(bar.labels(&[1, 2, 3, 4], &[]), expected);
    assert_eq!(bar.labels(&[], &["label"]), expected);
    assert_eq!(
        bar.labels(&[3, 99], &[]),
        [(3, "Lock vault".to_owned())].into()
    );
    assert!(bar.labels(&[1], &["enabled"]).is_empty());
    for (id, label) in LABELS {
        let value: OwnedValue = bar.call("GetProperty", &(id, "label")).unwrap();
        assert_eq!(String::try_from(value).unwrap(), label);
    }
    assert!(
        bar.call::<_, OwnedValue>("GetProperty", &(99, "label"))
            .is_err()
    );
    assert!(
        bar.call::<_, OwnedValue>("GetProperty", &(1, "colour"))
            .is_err()
    );
}

#[test]
fn a_bar_that_groups_its_clicks_reaches_every_action() {
    let bar = Bar::new();
    let click = |id: i32| (id, "clicked", Value::from(0i32), 0u32);
    for (id, action) in [
        (1, TrayMenuAction::Open),
        (2, TrayMenuAction::QuickAccess),
        (3, TrayMenuAction::Lock),
        (4, TrayMenuAction::Quit),
    ] {
        let unknown: Vec<i32> = bar.call("EventGroup", &(vec![click(id)],)).unwrap();
        assert!(unknown.is_empty());
        assert_eq!(bar.next_action(), action);
        bar.call::<_, ()>("Event", &click(id)).unwrap();
        assert_eq!(bar.next_action(), action);
    }
    let opened = (3, "opened", Value::from(0i32), 0u32);
    let unknown: Vec<i32> = bar
        .call("EventGroup", &(vec![opened, click(99), click(4)],))
        .unwrap();
    assert_eq!(unknown, [99]);
    assert_eq!(bar.next_action(), TrayMenuAction::Quit);
    assert!(bar.actions.try_recv().is_err());
}

#[test]
fn a_bar_can_prepare_the_menu_before_it_opens() {
    let bar = Bar::new();
    let (updates, unknown): (Vec<i32>, Vec<i32>) =
        bar.call("AboutToShowGroup", &(vec![0, 1, 99],)).unwrap();
    assert!(updates.is_empty());
    assert_eq!(unknown, [99]);
    assert!(!bar.call::<_, bool>("AboutToShow", &(0,)).unwrap());
}

#[test]
fn a_bar_can_read_the_layout_and_one_item_of_it() {
    let bar = Bar::new();
    let all: Vec<String> = Vec::new();
    let (_, (root, _, items)): DbusMenuLayout =
        bar.call("GetLayout", &(0, -1, all.clone())).unwrap();
    let named: Vec<(i32, String)> = items
        .into_iter()
        .map(|item| {
            let item = zbus::zvariant::Structure::try_from(item).unwrap();
            let (id, mut item, _): DbusMenuNode = item.try_into().unwrap();
            (id, String::try_from(item.remove("label").unwrap()).unwrap())
        })
        .collect();
    assert_eq!(root, 0);
    assert_eq!(named, LABELS.map(|(id, label)| (id, label.to_owned())));
    let (_, (_, _, items)): DbusMenuLayout = bar.call("GetLayout", &(0, 0, all.clone())).unwrap();
    assert!(items.is_empty());
    let (_, (id, mut item, items)): DbusMenuLayout =
        bar.call("GetLayout", &(3, -1, all.clone())).unwrap();
    assert_eq!((id, items.len()), (3, 0));
    let label = String::try_from(item.remove("label").unwrap()).unwrap();
    assert_eq!(label, "Lock vault");
    assert!(
        bar.call::<_, DbusMenuLayout>("GetLayout", &(99, -1, all))
            .is_err()
    );
}
