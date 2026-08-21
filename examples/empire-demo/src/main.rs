use egui_workbench::egui;
use egui_workbench::prelude::*;
use std::{thread, time::Duration};

const REFRESH_MARKET: Action<()> = Action::new("market.refresh");
const INSPECT_ORDER: Action<u64> = Action::new("orders.inspect");
const RECOMPUTE_OPPORTUNITIES: Action<()> = Action::new("market.recompute_opportunities");
const SAFE_MODE: Setting<bool> = Setting::new("workbench.safeMode");

#[derive(Debug)]
struct MarketConfig {
    venue: String,
}

#[derive(Debug)]
struct MarketRefreshService {
    message: String,
}

#[derive(Default)]
struct MarketWatcher;

#[derive(Clone, Debug)]
struct OpportunitiesRecomputed;

#[derive(Clone)]
struct Order {
    id: u64,
    item: String,
    station: String,
    profit_m: f64,
    roc: f64,
    confidence: f64,
    age_hours: u32,
}

struct EmpireApp {
    wallet_b: f64,
    deployed_b: f64,
    stale_minutes: u32,
    orders: Vec<Order>,
}

impl Application for EmpireApp {
    fn new(_cc: &egui_workbench::eframe::CreationContext<'_>) -> Self {
        Self {
            wallet_b: 4.81,
            deployed_b: 3.92,
            stale_minutes: 4,
            orders: vec![
                Order {
                    id: 901,
                    item: "Tritanium".into(),
                    station: "Jita 4-4".into(),
                    profit_m: 38.4,
                    roc: 0.142,
                    confidence: 0.92,
                    age_hours: 3,
                },
                Order {
                    id: 902,
                    item: "Megacyte".into(),
                    station: "Amarr VIII".into(),
                    profit_m: 21.7,
                    roc: 0.117,
                    confidence: 0.84,
                    age_hours: 14,
                },
                Order {
                    id: 903,
                    item: "Isogen".into(),
                    station: "Dodixie IX".into(),
                    profit_m: 13.9,
                    roc: 0.091,
                    confidence: 0.78,
                    age_hours: 29,
                },
                Order {
                    id: 904,
                    item: "Morphite".into(),
                    station: "Jita 4-4".into(),
                    profit_m: 44.1,
                    roc: 0.163,
                    confidence: 0.70,
                    age_hours: 52,
                },
            ],
        }
    }

    fn configure(wb: &mut WorkbenchBuilder<Self>) {
        wb.service(MarketConfig {
            venue: "The Forge".into(),
        });
        wb.service_factory::<MarketRefreshService, _>(|services| {
            let config = services.resolve::<MarketConfig>()?;
            Ok(MarketRefreshService {
                message: format!("{} market data refreshed", config.venue),
            })
        });

        let _registration = wb
            .managed_service(MarketWatcher)
            .depends_on::<MarketConfig>()
            .eager()
            .start(|_, cx| async move {
                cx.tasks.spawn_worker(
                    "Market watcher",
                    TaskScope::Service("market-watcher".into()),
                    RestartPolicy::OnFailure {
                        max_retries: 3,
                        backoff: Duration::from_millis(250),
                    },
                    |worker| async move {
                        worker.cancelled().await;
                        Ok(())
                    },
                );
                Ok(())
            })
            .health(|_| Ok(()))
            .stop(|_, cx| async move {
                cx.tasks
                    .cancel_scope(&TaskScope::Service("market-watcher".into()));
                Ok(())
            });

        wb.on::<OpportunitiesRecomputed>()
            .handler(|_app, _event, cx| {
                cx.notify(Notification::new(
                    NotificationKind::Success,
                    "Opportunity model",
                    "Background recompute completed and published a typed event.",
                ));
            });

        wb.setting(
            SettingDescriptor::typed(SAFE_MODE, "Safe mode", true)
                .description("Prevent actions that would mutate live game state.")
                .category("Trading")
                .scope(SettingScope::Workspace),
        );

        wb.activity::<EmpireSidebar>("empire", "Empire")
            .icon(icons::DIAMOND)
            .default();
        wb.activity::<OrdersSidebar>("orders", "Orders")
            .icon(icons::LIST_BULLETS);
        wb.activity::<AgentsSidebar>("agents", "Agents")
            .icon(icons::ROBOT);

        wb.pane::<EmpireOverview>("empire.overview", "Empire Overview")
            .icon(icons::DIAMOND)
            .singleton()
            .default_open();
        wb.pane::<OpportunityBoard>("orders.opportunities", "Opportunity Board")
            .icon(icons::TREND_UP)
            .singleton()
            .default_open();
        wb.pane_factory("order.detail", "Order", |reference| OrderDetail {
            id: reference.instance.as_str().parse().unwrap_or_default(),
        })
        .icon(icons::CHART_LINE_UP);

        wb.panel("agents", "Agents", AgentPanel::default());
        wb.inspector(SelectionInspector);

        wb.action(REFRESH_MARKET)
            .title("Market: Refresh")
            .description("Refresh local market data")
            .category("Market")
            .icon(icons::ARROWS_CLOCKWISE)
            .shortcut(keys::primary("R"))
            .handler(|app, (), cx| {
                let service = cx
                    .service::<MarketRefreshService>()
                    .map_err(|error| error.to_string())?;
                app.stale_minutes = 0;
                cx.notify(Notification::new(
                    NotificationKind::Success,
                    "Market refreshed",
                    &service.message,
                ));
                Ok(())
            });

        wb.action(INSPECT_ORDER)
            .title("Order: Inspect")
            .description("Open an order detail pane")
            .category("Orders")
            .when(context::SELECTION_KIND.eq("order".to_owned()))
            .handler(|_app, order_id, cx| {
                cx.navigate(NavigationRequest::Open(PaneRef::new(
                    "order.detail",
                    order_id.to_string(),
                )));
                Ok(())
            });

        wb.action(RECOMPUTE_OPPORTUNITIES)
            .title("Market: Recompute opportunities")
            .description("Run a cancelable background model pass")
            .category("Market")
            .handler(|_app, (), cx| {
                let tasks = cx.tasks().map_err(|error| error.to_string())?;
                let events = cx.events().map_err(|error| error.to_string())?;
                tasks.spawn_blocking(
                    TaskSpec::new("Recompute opportunity model")
                        .scope(TaskScope::Workspace("trading".into())),
                    move |task| {
                        for step in 0..=20 {
                            if task.is_cancelled() {
                                return Ok(());
                            }
                            task.detail(format!("Evaluating batch {step}/20"));
                            task.progress(step as f32 / 20.0);
                            thread::sleep(Duration::from_millis(80));
                        }
                        events.publish(OpportunitiesRecomputed);
                        Ok(())
                    },
                );
                Ok(())
            });

        wb.menu("market", "Market")
            .priority(100)
            .command(REFRESH_MARKET, ())
            .separator()
            .command(RECOMPUTE_OPPORTUNITIES, ());
        wb.toolbar("main")
            .priority(100)
            .command(REFRESH_MARKET, ())
            .command(RECOMPUTE_OPPORTUNITIES, ());
        wb.context_menu("opportunity.board")
            .command(REFRESH_MARKET, ())
            .separator()
            .command(RECOMPUTE_OPPORTUNITIES, ());

        wb.status("wallet", StatusSide::Left, 100, |app, ui, _cx| {
            ui.label(format!("{:.2}B liquid", app.wallet_b));
            ui.separator();
            ui.label(format!("{:.2}B deployed", app.deployed_b));
        });
        wb.status("freshness", StatusSide::Right, 100, |app, ui, cx| {
            let color = if app.stale_minutes > 10 {
                cx.theme.tokens.stale
            } else {
                cx.theme.tokens.success
            };
            ui.colored_label(color, format!("Fresh: {}m", app.stale_minutes));
        });
    }
}

#[derive(Default)]
struct EmpireSidebar;
impl Sidebar<EmpireApp> for EmpireSidebar {
    fn ui(&mut self, _app: &EmpireApp, ui: &mut egui::Ui, cx: &mut UiContext<'_, EmpireApp>) {
        section(ui, "OVERVIEW");
        if ui
            .selectable_label(false, format!("{} Empire overview", icons::DIAMOND))
            .clicked()
        {
            cx.open(PaneRef::singleton("empire.overview"));
        }
        if ui
            .selectable_label(false, format!("{} Opportunities", icons::TREND_UP))
            .clicked()
        {
            cx.open(PaneRef::singleton("orders.opportunities"));
        }
        ui.add_space(10.0);
        section(ui, "WORKSPACES");
        ui.label("Trading");
        ui.label("Logistics");
        ui.label("Industry");
        ui.label("Review");
    }
}

#[derive(Default)]
struct OrdersSidebar;
impl Sidebar<EmpireApp> for OrdersSidebar {
    fn ui(&mut self, app: &EmpireApp, ui: &mut egui::Ui, cx: &mut UiContext<'_, EmpireApp>) {
        section(ui, "ORDERS");
        if ui.button("Open opportunity board").clicked() {
            cx.open(PaneRef::singleton("orders.opportunities"));
        }
        ui.separator();
        for order in &app.orders {
            if ui
                .selectable_label(false, format!("{} · {}", order.item, order.station))
                .clicked()
            {
                cx.select(ObjectRef::new("order", order.id.to_string()).label(&order.item));
                cx.open(PaneRef::new("order.detail", order.id.to_string()));
            }
        }
    }
}

#[derive(Default)]
struct AgentsSidebar;
impl Sidebar<EmpireApp> for AgentsSidebar {
    fn ui(&mut self, _app: &EmpireApp, ui: &mut egui::Ui, _cx: &mut UiContext<'_, EmpireApp>) {
        section(ui, "AGENTS");
        ui.label("Planner · idle");
        ui.label("Market watcher · running");
        ui.label("Reconciler · idle");
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Agent-visible actions use the same semantic Action registry as buttons and shortcuts.").small());
    }
}

#[derive(Default)]
struct EmpireOverview;
impl Pane<EmpireApp> for EmpireOverview {
    fn title(&self, _app: &EmpireApp) -> String {
        "Empire Overview".into()
    }

    fn ui(&mut self, app: &EmpireApp, ui: &mut egui::Ui, cx: &mut PaneContext<'_, EmpireApp>) {
        ui.heading("Empire overview");
        if let Some(config) = cx.services.get::<MarketConfig>() {
            ui.weak(format!("Service-backed market region: {}", config.venue));
        }
        ui.horizontal_wrapped(|ui| {
            metric(ui, "Liquid ISK", format!("{:.2}B", app.wallet_b));
            metric(ui, "Deployed", format!("{:.2}B", app.deployed_b));
            metric(ui, "Open orders", app.orders.len().to_string());
            metric(ui, "Freshness", format!("{}m", app.stale_minutes));
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui
                .button(format!("{} Refresh market", icons::ARROWS_CLOCKWISE))
                .clicked()
            {
                cx.invoke(REFRESH_MARKET, ());
            }
            if ui.button("Start example background task").clicked() {
                cx.invoke(RECOMPUTE_OPPORTUNITIES, ());
            }
        });
        ui.add_space(12.0);
        ui.group(|ui| {
            ui.strong("Today's highest-value actions");
            ui.label("• Reprice high-confidence Jita orders");
            ui.label("• Move stranded mineral stock to Jita");
            ui.label("• Review two orders older than 48h");
        });
    }
}

#[derive(Default)]
struct OpportunityBoard;
impl Pane<EmpireApp> for OpportunityBoard {
    fn title(&self, _app: &EmpireApp) -> String {
        "Opportunity Board".into()
    }

    fn ui(&mut self, app: &EmpireApp, ui: &mut egui::Ui, cx: &mut PaneContext<'_, EmpireApp>) {
        ui.horizontal(|ui| {
            let heading = ui.heading("Opportunity board");
            heading.context_menu(|ui| {
                cx.render_context_menu("opportunity.board", ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label("Rank: capital efficiency");
            });
        });
        ui.separator();
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("opportunities.grid")
                .striped(true)
                .min_col_width(90.0)
                .show(ui, |ui| {
                    for heading in ["Item", "Station", "Profit", "ROC", "Confidence", "Age"] {
                        ui.strong(heading);
                    }
                    ui.end_row();
                    for order in &app.orders {
                        let selected = cx
                            .selection
                            .primary()
                            .is_some_and(|s| s.kind == "order" && s.id == order.id.to_string());
                        if ui.selectable_label(selected, &order.item).clicked() {
                            cx.select(
                                ObjectRef::new("order", order.id.to_string()).label(&order.item),
                            );
                        }
                        ui.label(&order.station);
                        ui.label(format!("{:.1}M", order.profit_m));
                        ui.label(format!("{:.1}%", order.roc * 100.0));
                        ui.label(format!("{:.0}%", order.confidence * 100.0));
                        ui.label(format!("{}h", order.age_hours));
                        if ui.small_button("Open").clicked() {
                            cx.open(PaneRef::new("order.detail", order.id.to_string()));
                        }
                        ui.end_row();
                    }
                });
        });
    }
}

struct OrderDetail {
    id: u64,
}
impl Pane<EmpireApp> for OrderDetail {
    fn title(&self, app: &EmpireApp) -> String {
        app.orders
            .iter()
            .find(|order| order.id == self.id)
            .map_or_else(
                || format!("Order {}", self.id),
                |order| format!("{} · {}", order.item, order.station),
            )
    }

    fn ui(&mut self, app: &EmpireApp, ui: &mut egui::Ui, cx: &mut PaneContext<'_, EmpireApp>) {
        let Some(order) = app.orders.iter().find(|order| order.id == self.id) else {
            EmptyState::new("Order not found", "The backing order no longer exists.").show(ui);
            return;
        };
        ui.heading(&order.item);
        PropertyGrid::new("order.detail.properties").show(ui, |grid| {
            grid.row("Order ID", order.id.to_string());
            grid.row("Station", &order.station);
            grid.row("Expected profit", format!("{:.1}M ISK", order.profit_m));
            grid.row("Return on capital", format!("{:.1}%", order.roc * 100.0));
            grid.row("Confidence", format!("{:.0}%", order.confidence * 100.0));
            grid.row("Age", format!("{} hours", order.age_hours));
        });
        ui.separator();
        if ui.button("Make this the active selection").clicked() {
            cx.select(ObjectRef::new("order", order.id.to_string()).label(&order.item));
        }
        if ui.button("Invoke typed Inspect action").clicked() {
            cx.invoke(INSPECT_ORDER, order.id);
        }
    }
}

struct SelectionInspector;
impl Inspector<EmpireApp> for SelectionInspector {
    fn ui(&mut self, app: &EmpireApp, ui: &mut egui::Ui, cx: &mut UiContext<'_, EmpireApp>) {
        let Some(selection) = cx.selection.primary() else {
            EmptyState::new("Nothing selected", "Select an order to inspect it.")
                .icon(icons::DIAMOND)
                .show(ui);
            return;
        };
        PropertyGrid::new("selection.inspector").show(ui, |grid| {
            grid.row("Kind", &selection.kind);
            grid.row("ID", &selection.id);
            grid.row("Label", selection.label.as_deref().unwrap_or("—"));
        });
        if selection.kind == "order" {
            if let Ok(id) = selection.id.parse::<u64>() {
                if let Some(order) = app.orders.iter().find(|order| order.id == id) {
                    ui.separator();
                    ui.label(format!("{} at {}", order.item, order.station));
                    if ui.button("Open detail").clicked() {
                        cx.open(PaneRef::new("order.detail", id.to_string()));
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct AgentPanel {
    messages: Vec<String>,
}
impl BottomPanel<EmpireApp> for AgentPanel {
    fn ui(&mut self, _app: &EmpireApp, ui: &mut egui::Ui, _cx: &mut UiContext<'_, EmpireApp>) {
        ui.horizontal(|ui| {
            ui.strong("Agent conversations");
            if ui.small_button("Simulate event").clicked() {
                self.messages
                    .push("Planner: recomputed deployment candidates".into());
            }
        });
        for message in self.messages.iter().rev() {
            ui.label(message);
        }
        if self.messages.is_empty() {
            ui.weak("No agent messages yet.");
        }
    }
}

fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().strong().weak());
}

fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    ui.group(|ui| {
        ui.set_min_width(130.0);
        ui.weak(label);
        ui.label(egui::RichText::new(value).size(20.0).strong());
    });
}

fn main() -> Result<(), egui_workbench::WorkbenchError> {
    Workbench::<EmpireApp>::new("dev.egui-workbench.empire-demo")
        .title("Empire · egui-workbench demo")
        .preset(Preset::VsCode)
        .run()
}
