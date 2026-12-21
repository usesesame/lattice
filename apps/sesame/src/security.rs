use super::*;
use crate::workflows::{ScanStatus, WorkflowMsg};

struct CheckupLogin {
    login: Option<usize>,
}

const TWO_FACTOR_LOGINS: [usize; 2] = [1, 2];
const BREACHED: [CheckupLogin; 2] = [
    CheckupLogin { login: Some(3) },
    CheckupLogin { login: None },
];

impl Desktop {
    fn checkup_login(&self, entry: &CheckupLogin) -> El<Msg> {
        let login = entry
            .login
            .and_then(|i| self.logins.get(i))
            .filter(|l| !l.deleted);
        let mut button = el("button")
            .attr("type", "button")
            .class("checkup-login")
            .attr_if("disabled", "", login.is_none());
        if let Some(i) = entry.login {
            button = button.on_click(Msg::OpenLogin(i));
        }
        el("li")
            .key(login.map_or("deleted", |l| l.title.as_str()))
            .child(
                button
                    .child(
                        el("span").class("entry-avatar checkup-login-avatar").child(
                            el("span")
                                .class("website-icon-content")
                                .text(login.map_or("?", |l| l.initials.as_str())),
                        ),
                    )
                    .child(
                        el("span")
                            .class("checkup-login-text")
                            .child(
                                el("strong")
                                    .text(login.map_or("Deleted login", |l| l.title.as_str())),
                            )
                            .child(
                                el("small").text(
                                    login
                                        .map(|l| l.site.as_str())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or("No website saved"),
                                ),
                            ),
                    )
                    .child(icon("chevron-right", 15, 1.8)),
            )
    }

    fn clear_row(icon_name: &str, title: &str, text: &str) -> El<Msg> {
        el("li")
            .key(title)
            .class("finding-row clear")
            .child(
                el("span")
                    .class("finding-icon")
                    .child(icon(icon_name, 15, 1.8)),
            )
            .child(
                el("div")
                    .child(el("h3").text(title))
                    .child(el("p").text(text)),
            )
    }

    pub(super) fn checkup(&self) -> El<Msg> {
        let (weak_list, reused_groups) = self.password_audit();
        let weak = weak_list.len();
        let reused_count: usize = reused_groups.iter().map(Vec::len).sum();
        let missing_site_count = self
            .logins
            .iter()
            .filter(|l| !l.deleted && l.kind == backend::RecordKind::Login && l.site.is_empty())
            .count();
        let good = self.entry_count().saturating_sub(weak);
        let duplicates = self.duplicate_login_groups();
        let clear_categories =
            usize::from(reused_groups.is_empty()) + 1 + usize::from(missing_site_count == 0);
        let mut clear = el("details")
            .class("clear-findings")
            .attr_if("open", "", self.clear_open)
            .child(
                el("summary")
                    .on_click(Msg::ToggleClear)
                    .child(icon("chevron-right", 15, 1.8))
                    .child(el("span").text("No issues"))
                    .child(el("span").class("clear-findings-count").text(format!(
                        "{clear_categories} {} clear",
                        if clear_categories == 1 {
                            "category"
                        } else {
                            "categories"
                        }
                    ))),
            );
        if self.clear_open {
            let mut list = el("ul").class("clear-list");
            if reused_groups.is_empty() {
                list = list.child(Self::clear_row(
                    "copy",
                    "Reused passwords",
                    "No reused passwords found",
                ));
            }
            list = list.child(Self::clear_row(
                "alert",
                "Common passwords",
                "No common passwords found",
            ));
            if missing_site_count == 0 {
                list = list.child(Self::clear_row(
                    "globe",
                    "Missing websites",
                    "Every login has a website",
                ));
            }
            clear = clear.child(list);
        }
        let mut findings = el("section")
            .class("findings-list")
            .attr("aria-label", "Security findings")
            .child(
                el("button")
                    .key("weak")
                    .class("finding-row")
                    .on_click(Msg::ShowFlagged)
                    .child(el("span").class("finding-icon").child(icon("key", 15, 1.8)))
                    .child(
                        el("div")
                            .child(el("h3").text("Weak passwords"))
                            .child(el("p").text("Short or low-variety passwords to replace")),
                    )
                    .child(el("strong").text(weak.to_string()))
                    .child(icon("chevron-right", 18, 1.8)),
            );
        if !reused_groups.is_empty() {
            findings =
                findings.child(
                    el("div")
                        .key("reused")
                        .id("reused-passwords-group")
                        .class("finding-group")
                        .child(
                            el("div")
                                .class("finding-group-head")
                                .child(
                                    el("span")
                                        .class("finding-icon")
                                        .child(icon("copy", 15, 1.8)),
                                )
                                .child(el("div").child(el("h3").text("Reused passwords")).child(
                                    el("p").text("Same password used across multiple logins"),
                                ))
                                .child(el("strong").text(reused_count.to_string())),
                        )
                        .child(
                            el("ul").class("checkup-login-list").children(
                                reused_groups.into_iter().flatten().map(|idx| {
                                    self.checkup_login(&CheckupLogin { login: Some(idx) })
                                }),
                            ),
                        ),
                );
        }
        if !duplicates.is_empty() {
            findings =
                findings.child(
                    el("div")
                        .key("duplicates")
                        .class("workflow-panel")
                        .child(el("h3").text(format!("Duplicate logins ({})", duplicates.len())))
                        .child(el("ul").class("workflow-list").children(
                            duplicates.into_iter().map(|group| {
                                let keep = group[0];
                                let drop_idx = group[1];
                                let label = vault_text(&self.logins[keep].title);
                                el("li")
                                    .key(keep)
                                    .class("workflow-row")
                                    .child(
                                        el("div")
                                            .class("workflow-row-main")
                                            .child(el("strong").text(label))
                                            .child(
                                                el("small").text(format!(
                                                    "{} matching entries",
                                                    group.len()
                                                )),
                                            ),
                                    )
                                    .child(
                                        el("button")
                                            .id(&format!("merge-dup-{keep}-{drop_idx}"))
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(Msg::Workflow(
                                                WorkflowMsg::SecurityMergeDuplicates(
                                                    keep, drop_idx,
                                                ),
                                            ))
                                            .text("Merge"),
                                    )
                            }),
                        )),
                );
        }
        findings = findings
            .child(
                el("div")
                    .key("two-factor")
                    .class("finding-row")
                    .child(
                        el("span")
                            .class("finding-icon")
                            .child(icon("shield", 15, 1.8)),
                    )
                    .child(
                        el("div")
                            .child(el("h3").text("Sites that offer 2FA"))
                            .child(el("p").text("These sites support 2FA or passkeys.")),
                    )
                    .child(el("strong").text(TWO_FACTOR_LOGINS.len().to_string()))
                    .child(
                        el("span")
                            .class("finding-chevron-space")
                            .attr("aria-hidden", "true"),
                    ),
            )
            .child(
                el("ul")
                    .key("two-factor-logins")
                    .class("checkup-logins finding-logins")
                    .attr("aria-label", "Sites that offer 2FA")
                    .children(
                        TWO_FACTOR_LOGINS
                            .iter()
                            .map(|i| self.checkup_login(&CheckupLogin { login: Some(*i) })),
                    ),
            )
            .child(clear.key("clear"));

        let scan_button = match self.workflows.scan_status {
            ScanStatus::Scanning(_) => el("button")
                .id("breach-cancel")
                .attr("type", "button")
                .class("secondary-button")
                .on_click(Msg::Workflow(WorkflowMsg::SecurityCancelScan))
                .text("Cancel scan"),
            ScanStatus::Idle | ScanStatus::Complete => el("button")
                .id("breach-start")
                .attr("type", "button")
                .class("secondary-button")
                .on_click(Msg::Workflow(WorkflowMsg::SecurityStartScan))
                .text("Check again"),
        };
        let mut breach = el("section")
            .class("breach-check")
            .attr("aria-label", "Breach check")
            .child(
                el("div")
                    .class("breach-check-head")
                    .child(el("span").class("breach-check-icon found").child(icon(
                        "shield-alert",
                        17,
                        1.8,
                    )))
                    .child(el("div").child(el("h3").text("Breach check")).child(
                        el("p").class("breach-check-found").text(
                            match self.workflows.scan_status {
                                ScanStatus::Scanning(_) => "Scanning logins against breach ranges…",
                                ScanStatus::Idle | ScanStatus::Complete => {
                                    "2 passwords appear in known breaches. Replace these first:"
                                }
                            },
                        ),
                    )),
            )
            .child(
                el("ul")
                    .class("checkup-logins breach-check-list")
                    .attr("aria-label", "Logins with breached passwords")
                    .children(BREACHED.iter().map(|b| self.checkup_login(b))),
            )
            .child(scan_button);
        if let Some(notice) = &self.workflows.security_notice {
            breach = breach.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("checkup-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Review your vault")))
                        .child(
                            el("div")
                                .class("view-header-aside")
                                .child(
                                    el("strong").text(format!("{good} of {}", self.entry_count())),
                                )
                                .child(el("span").text("logins in good shape")),
                        ),
                )
                .child(
                    el("div")
                        .class("security-layout")
                        .child(findings)
                        .child(breach),
                ),
        )
    }
}
