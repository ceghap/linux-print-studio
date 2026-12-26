mod printer;

use std::path::PathBuf;

use gpui::{
    App, Bounds, Context, ObjectFit, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, img, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use printer::{
    CupsQueue, DependencyStatus, DiscoverySnapshot, NetworkPrinter, PrintJob, PrintRequest,
    SaneScanner, ScanRequest,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Overview,
    Print,
    Scan,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Info,
    Success,
    Error,
}

struct CanonStudioApp {
    tab: ActiveTab,
    is_discovering: bool,
    is_printing: bool,
    is_scanning: bool,
    is_setting_up_cups: bool,

    manual_ip: String,
    network_printers: Vec<NetworkPrinter>,
    cups_queues: Vec<CupsQueue>,
    scanners: Vec<SaneScanner>,
    has_scangearmp2: bool,
    active_jobs: Vec<PrintJob>,
    available_ppd: Option<String>,
    dependencies: Vec<DependencyStatus>,

    // Print state
    selected_queue: Option<String>,
    selected_file: Option<PathBuf>,
    copies: u32,
    paper_size: &'static str,
    color_mode: &'static str,
    quality: &'static str,
    fit_to_page: bool,

    // Scan state
    selected_scanner: Option<String>,
    scan_dpi: u32,
    scan_mode: &'static str,
    scan_format: &'static str,
    scan_output_dir: PathBuf,
    last_scanned_file: Option<PathBuf>,

    // Status bar
    status_message: SharedString,
    status_kind: StatusKind,
}

impl CanonStudioApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let app = Self {
            tab: ActiveTab::Overview,
            is_discovering: false,
            is_printing: false,
            is_scanning: false,
            is_setting_up_cups: false,

            manual_ip: "192.168.1.12".to_string(),
            network_printers: Vec::new(),
            cups_queues: Vec::new(),
            scanners: Vec::new(),
            has_scangearmp2: false,
            active_jobs: Vec::new(),
            available_ppd: None,
            dependencies: Vec::new(),

            selected_queue: None,
            selected_file: None,
            copies: 1,
            paper_size: "A4",
            color_mode: "RGB",
            quality: "4",
            fit_to_page: true,

            selected_scanner: None,
            scan_dpi: 300,
            scan_mode: "Color",
            scan_format: "png",
            scan_output_dir: printer::default_scans_dir(),
            last_scanned_file: None,

            status_message: "Scanning local network for Canon E470...".into(),
            status_kind: StatusKind::Info,
        };

        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |app, cx| app.refresh_discovery(cx));
        })
        .detach();

        app
    }

    fn set_status(&mut self, msg: impl Into<SharedString>, kind: StatusKind) {
        self.status_message = msg.into();
        self.status_kind = kind;
    }

    fn apply_snapshot(&mut self, snap: DiscoverySnapshot) {
        self.network_printers = snap.network_printers;
        self.cups_queues = snap.cups_queues;
        self.scanners = snap.scanners;
        self.has_scangearmp2 = snap.has_scangearmp2;
        self.active_jobs = snap.active_jobs;
        self.available_ppd = snap.available_ppd;
        self.dependencies = snap.dependencies;

        // Auto-select best CUPS queue (prefer wireless & accepting)
        if self.selected_queue.as_ref().is_none_or(|q| {
            !self.cups_queues.iter().any(|item| &item.name == q)
        }) {
            self.selected_queue = self
                .cups_queues
                .iter()
                .find(|q| q.is_wireless && q.accepting)
                .or_else(|| self.cups_queues.iter().find(|q| q.name.contains("E470")))
                .or_else(|| self.cups_queues.first())
                .map(|q| q.name.clone());
        }

        // Auto-select first SANE scanner
        if self.selected_scanner.as_ref().is_none_or(|s| {
            !self.scanners.iter().any(|item| &item.device_id == s)
        }) {
            self.selected_scanner = self
                .scanners
                .iter()
                .find(|s| s.description.to_lowercase().contains("e470"))
                .or_else(|| self.scanners.first())
                .map(|s| s.device_id.clone());
        }

        // Update manual_ip if mDNS discovered one
        if let Some(first) = self.network_printers.first() {
            self.manual_ip = first.ip.clone();
        }
    }

    fn refresh_discovery(&mut self, cx: &mut Context<Self>) {
        if self.is_discovering {
            return;
        }
        self.is_discovering = true;
        self.set_status("Discovering wireless printers, CUPS queues, and scanners...", StatusKind::Info);
        cx.notify();

        let ip = self.manual_ip.clone();
        cx.spawn(async move |this, cx| {
            let snap = cx
                .background_executor()
                .spawn(async move { printer::discover_all(Some(&ip)) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.is_discovering = false;
                let net_count = snap.network_printers.len();
                let queue_count = snap.cups_queues.len();
                let scan_count = snap.scanners.len();
                app.apply_snapshot(snap);
                app.set_status(
                    format!(
                        "Discovery complete: {net_count} network printer(s), {queue_count} CUPS queue(s), {scan_count} SANE scanner(s)."
                    ),
                    StatusKind::Success,
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn setup_wireless_cups(&mut self, ip: String, cx: &mut Context<Self>) {
        if self.is_setting_up_cups {
            return;
        }
        self.is_setting_up_cups = true;
        self.set_status(
            format!("Configuring wireless CUPS queue 'Canon-E470-WiFi' at {ip}:9100..."),
            StatusKind::Info,
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { printer::setup_wireless_cups_queue(&ip, "Canon-E470-WiFi") })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.is_setting_up_cups = false;
                match result {
                    Ok(msg) => {
                        app.selected_queue = Some("Canon-E470-WiFi".to_string());
                        app.set_status(msg, StatusKind::Success);
                        app.refresh_discovery(cx);
                    }
                    Err(err) => {
                        app.set_status(err, StatusKind::Error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_print_file(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Select Document or Image to Print")
                        .add_filter("Printable Files", &["pdf", "png", "jpg", "jpeg", "txt"])
                        .add_filter("All Files", &["*"])
                        .pick_file()
                })
                .await;

            if let Some(path) = picked {
                let _ = this.update(cx, |app, cx| {
                    app.set_status(
                        format!("Selected file: {}", path.display()),
                        StatusKind::Info,
                    );
                    app.selected_file = Some(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn submit_print(&mut self, cx: &mut Context<Self>) {
        if self.is_printing {
            return;
        }
        let Some(queue) = self.selected_queue.clone() else {
            self.set_status("Select or create a CUPS printer queue first.", StatusKind::Error);
            cx.notify();
            return;
        };
        let Some(file_path) = self.selected_file.clone() else {
            self.set_status("Choose a file to print first.", StatusKind::Error);
            cx.notify();
            return;
        };

        self.is_printing = true;
        self.set_status(format!("Sending print job to {queue}..."), StatusKind::Info);
        cx.notify();

        let req = PrintRequest {
            queue_name: queue,
            file_path,
            copies: self.copies,
            paper_size: self.paper_size.to_string(),
            color_mode: self.color_mode.to_string(),
            quality: self.quality.to_string(),
            fit_to_page: self.fit_to_page,
        };

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let res = printer::submit_print_job(&req);
                    let jobs = printer::list_print_jobs();
                    (res, jobs)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.is_printing = false;
                app.active_jobs = result.1;
                match result.0 {
                    Ok(msg) => app.set_status(msg, StatusKind::Success),
                    Err(err) => app.set_status(err, StatusKind::Error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_job(&mut self, job_id: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let res = printer::cancel_print_job(&job_id);
                    let jobs = printer::list_print_jobs();
                    (res, jobs)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.active_jobs = result.1;
                match result.0 {
                    Ok(msg) => app.set_status(msg, StatusKind::Success),
                    Err(err) => app.set_status(err, StatusKind::Error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_scan_folder(&mut self, cx: &mut Context<Self>) {
        let current = self.scan_output_dir.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Select Scan Output Folder")
                        .set_directory(current)
                        .pick_folder()
                })
                .await;

            if let Some(dir) = picked {
                let _ = this.update(cx, |app, cx| {
                    app.scan_output_dir = dir.clone();
                    app.set_status(format!("Scan folder: {}", dir.display()), StatusKind::Info);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.is_scanning {
            return;
        }
        let Some(device_id) = self.selected_scanner.clone() else {
            self.set_status(
                "No SANE scanner selected. Try Refresh or launch ScanGear MP2 for Wi-Fi.",
                StatusKind::Error,
            );
            cx.notify();
            return;
        };

        self.is_scanning = true;
        self.set_status(
            format!("Scanning at {} DPI ({})...", self.scan_dpi, self.scan_mode),
            StatusKind::Info,
        );
        cx.notify();

        let req = ScanRequest {
            device_id,
            resolution: self.scan_dpi,
            mode: self.scan_mode.to_string(),
            format: self.scan_format.to_string(),
            output_dir: self.scan_output_dir.clone(),
            file_stem: "canon_e470_scan".to_string(),
        };

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { printer::run_scan(&req) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.is_scanning = false;
                match result {
                    Ok(path) => {
                        app.set_status(
                            format!("Scan saved to {}", path.display()),
                            StatusKind::Success,
                        );
                        app.last_scanned_file = Some(path);
                    }
                    Err(err) => {
                        app.set_status(err, StatusKind::Error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn primary_online_printer(&self) -> Option<&NetworkPrinter> {
        self.network_printers.iter().find(|p| p.online)
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let online_printer = self.primary_online_printer();
        let badge_bg = if online_printer.is_some() {
            rgb(0x123524)
        } else {
            rgb(0x3b1f24)
        };
        let badge_fg = if online_printer.is_some() {
            rgb(0x4ade80)
        } else {
            rgb(0xf87171)
        };
        let badge_text = if let Some(p) = online_printer {
            format!("Wi-Fi Online • {}", p.ip)
        } else if self.is_discovering {
            "Searching Wi-Fi…".to_string()
        } else {
            "Printer Offline".to_string()
        };

        let admin_url = online_printer
            .map(|p| p.admin_url.clone())
            .unwrap_or_else(|| format!("http://{}/", self.manual_ip));

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_5()
            .py_3()
            .bg(rgb(0x161922))
            .border_b_1()
            .border_color(rgb(0x262b38))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(0xf8fafc))
                            .child("Canon E470 Studio"),
                    )
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(badge_bg)
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(badge_fg)
                            .child(badge_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.tab_button("Overview", ActiveTab::Overview, cx))
                    .child(self.tab_button("Print", ActiveTab::Print, cx))
                    .child(self.tab_button("Scan", ActiveTab::Scan, cx))
                    .child(
                        div()
                            .id("btn-refresh")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(0x232836))
                            .hover(|s| s.bg(rgb(0x2e3547)))
                            .text_xs()
                            .text_color(rgb(0xe2e8f0))
                            .cursor_pointer()
                            .on_click(cx.listener(|app, _, _, cx| app.refresh_discovery(cx)))
                            .child(if self.is_discovering {
                                "Refreshing..."
                            } else {
                                "Refresh"
                            }),
                    )
                    .child(
                        div()
                            .id("btn-webui")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(0x232836))
                            .hover(|s| s.bg(rgb(0x2e3547)))
                            .text_xs()
                            .text_color(rgb(0x93c5fd))
                            .cursor_pointer()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Err(e) = printer::open_with_system(&admin_url) {
                                    app.set_status(e, StatusKind::Error);
                                    cx.notify();
                                }
                            }))
                            .child("Web UI"),
                    ),
            )
    }

    fn tab_button(
        &self,
        label: &'static str,
        tab: ActiveTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.tab == tab;
        div()
            .id(SharedString::from(format!("tab-{label}")))
            .px_3p5()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .font_weight(gpui::FontWeight::MEDIUM)
            .bg(if active { rgb(0x2563eb) } else { rgb(0x1e222d) })
            .text_color(if active { rgb(0xffffff) } else { rgb(0x94a3b8) })
            .hover(|s| {
                s.bg(if active {
                    rgb(0x1d4ed8)
                } else {
                    rgb(0x282e3d)
                })
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.tab = tab;
                cx.notify();
            }))
            .child(label)
    }

    fn render_overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_wireless_queue = self.cups_queues.iter().any(|q| q.is_wireless);
        let setup_ip = self
            .primary_online_printer()
            .map(|p| p.ip.clone())
            .unwrap_or_else(|| self.manual_ip.clone());

        div()
            .flex()
            .flex_col()
            .gap_4()
            // Wireless Devices Card
            .child(
                card("Wireless Canon E470 Discovery").child(
                    if self.network_printers.is_empty() {
                        div()
                            .text_sm()
                            .text_color(rgb(0x94a3b8))
                            .child("No Canon E470 found via mDNS yet. Ensure the printer is on the same Wi-Fi and click Refresh.")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .children(self.network_printers.iter().map(|p| {
                                let ports = if p.open_ports.is_empty() {
                                    "none".to_string()
                                } else {
                                    p.open_ports
                                        .iter()
                                        .map(|port| port.to_string())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                };
                                let ip_for_setup = p.ip.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .p_3()
                                    .rounded_md()
                                    .bg(rgb(0x12151c))
                                    .border_1()
                                    .border_color(rgb(0x272d3d))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0xf1f5f9))
                                                    .child(format!("{} ({})", p.name, p.ip)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x94a3b8))
                                                    .child(format!(
                                                        "Host: {} • Open TCP ports: [{}]",
                                                        p.hostname, ports
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("setup-{}", p.ip)))
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(if has_wireless_queue {
                                                rgb(0x1e293b)
                                            } else {
                                                rgb(0x2563eb)
                                            })
                                            .hover(|s| s.bg(rgb(0x1d4ed8)))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0xffffff))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.setup_wireless_cups(ip_for_setup.clone(), cx);
                                            }))
                                            .child(if self.is_setting_up_cups {
                                                "Configuring..."
                                            } else if has_wireless_queue {
                                                "Re-sync Wireless Queue"
                                            } else {
                                                "Set Up Wireless Print Queue"
                                            }),
                                    )
                            }))
                            .into_any_element()
                    },
                ),
            )
            // CUPS Queues Card
            .child(
                card("CUPS Printer Queues").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(self.cups_queues.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0x94a3b8))
                                    .child("No CUPS queues found."),
                            )
                        })
                        .children(self.cups_queues.iter().map(|q| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .p_2p5()
                                .rounded_md()
                                .bg(rgb(0x12151c))
                                .border_1()
                                .border_color(rgb(0x252b3b))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(0xf8fafc))
                                                .child(q.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x94a3b8))
                                                .child(q.uri.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(pill(
                                            if q.is_wireless { "Wi-Fi" } else { "USB" },
                                            if q.is_wireless {
                                                rgb(0x172554)
                                            } else {
                                                rgb(0x27272a)
                                            },
                                            if q.is_wireless {
                                                rgb(0x60a5fa)
                                            } else {
                                                rgb(0xa1a1aa)
                                            },
                                        ))
                                        .child(pill(
                                            if q.accepting { "Ready" } else { "Paused/Unplugged" },
                                            if q.accepting {
                                                rgb(0x123524)
                                            } else {
                                                rgb(0x3f2e15)
                                            },
                                            if q.accepting {
                                                rgb(0x4ade80)
                                            } else {
                                                rgb(0xfbbf24)
                                            },
                                        )),
                                )
                        }))
                        .when(!has_wireless_queue, |d| {
                            let ip_clone = setup_ip.clone();
                            d.child(
                                div()
                                    .mt_2()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .p_2p5()
                                    .rounded_md()
                                    .bg(rgb(0x1b2436))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0xbfdbfe))
                                            .child("Tip: Add 'Canon-E470-WiFi' over socket://:9100 to print wirelessly without USB."),
                                    )
                                    .child(
                                        div()
                                            .id("btn-quick-setup")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgb(0x2563eb))
                                            .text_xs()
                                            .text_color(rgb(0xffffff))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.setup_wireless_cups(ip_clone.clone(), cx);
                                            }))
                                            .child("Add Canon-E470-WiFi"),
                                    ),
                            )
                        }),
                ),
            )
            // Scanners Card
            .child(
                card("Scanner Backends").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(self.scanners.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0x94a3b8))
                                    .child("No SANE scanners detected right now."),
                            )
                        })
                        .children(self.scanners.iter().map(|s| {
                            div()
                                .p_2p5()
                                .rounded_md()
                                .bg(rgb(0x12151c))
                                .border_1()
                                .border_color(rgb(0x252b3b))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(0xf1f5f9))
                                        .child(s.description.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x94a3b8))
                                        .child(s.device_id.clone()),
                                )
                        }))
                        .when(self.has_scangearmp2, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .p_2p5()
                                    .rounded_md()
                                    .bg(rgb(0x12151c))
                                    .border_1()
                                    .border_color(rgb(0x252b3b))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0xcbd5e1))
                                            .child("Canon ScanGear MP2 is installed (supports Canon CHMP wireless scanning)."),
                                    )
                                    .child(
                                        div()
                                            .id("btn-scangear-overview")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgb(0x232836))
                                            .hover(|s| s.bg(rgb(0x2e3547)))
                                            .text_xs()
                                            .text_color(rgb(0x93c5fd))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                match printer::launch_scangearmp2() {
                                                    Ok(m) => app.set_status(m, StatusKind::Success),
                                                    Err(e) => app.set_status(e, StatusKind::Error),
                                                }
                                                cx.notify();
                                            }))
                                            .child("Launch ScanGear MP2"),
                                    ),
                            )
                        }),
                ),
            )
            // System Dependencies Card
            .child(
                card("System Dependencies").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(self.dependencies.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0x94a3b8))
                                    .child("Checking installed Linux printing & scanning tools..."),
                            )
                        })
                        .children(self.dependencies.iter().map(|dep| {
                            let (badge_label, badge_bg, badge_fg) = if dep.available {
                                ("Installed", rgb(0x123524), rgb(0x4ade80))
                            } else if dep.required {
                                ("Missing", rgb(0x451a1a), rgb(0xf87171))
                            } else {
                                ("Optional", rgb(0x27272a), rgb(0xa1a1aa))
                            };
                            let subtitle = if dep.available {
                                dep.purpose.clone()
                            } else {
                                format!("{} — {}", dep.purpose, dep.hint)
                            };
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .p_2p5()
                                .rounded_md()
                                .bg(rgb(0x12151c))
                                .border_1()
                                .border_color(rgb(0x252b3b))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(0xf8fafc))
                                                .child(dep.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(if dep.available {
                                                    rgb(0x94a3b8)
                                                } else if dep.required {
                                                    rgb(0xfca5a5)
                                                } else {
                                                    rgb(0x94a3b8)
                                                })
                                                .child(subtitle),
                                        ),
                                )
                                .child(pill(badge_label, badge_bg, badge_fg))
                        }))
                        .when(
                            self.dependencies.iter().any(|d| d.required && !d.available),
                            |d| {
                                d.child(
                                    div()
                                        .mt_1()
                                        .p_2p5()
                                        .rounded_md()
                                        .bg(rgb(0x2a1818))
                                        .text_xs()
                                        .text_color(rgb(0xfecaca))
                                        .child("Some required tools are missing. Run ./scripts/install-deps.sh (or see README.md) to install dependencies for your Linux distro."),
                                )
                            },
                        ),
                ),
            )
    }

    fn render_print(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let file_label = self
            .selected_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "No file selected (PDF, PNG, JPG, TXT)".to_string());

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card("Document & Target Queue").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .p_3()
                                .rounded_md()
                                .bg(rgb(0x12151c))
                                .border_1()
                                .border_color(rgb(0x272d3d))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(if self.selected_file.is_some() {
                                            rgb(0xf8fafc)
                                        } else {
                                            rgb(0x94a3b8)
                                        })
                                        .child(file_label),
                                )
                                .child(
                                    div()
                                        .id("btn-pick-file")
                                        .px_3p5()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(rgb(0x2563eb))
                                        .hover(|s| s.bg(rgb(0x1d4ed8)))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.pick_print_file(cx);
                                        }))
                                        .child("Choose File…"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x94a3b8))
                                        .child("Printer Queue:"),
                                )
                                .children(self.cups_queues.iter().map(|q| {
                                    let selected =
                                        self.selected_queue.as_deref() == Some(q.name.as_str());
                                    let name = q.name.clone();
                                    let tag = if q.is_wireless { "Wi-Fi" } else { "USB" };
                                    div()
                                        .id(SharedString::from(format!("q-{}", q.name)))
                                        .px_2p5()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .text_xs()
                                        .bg(if selected {
                                            rgb(0x2563eb)
                                        } else {
                                            rgb(0x1e222d)
                                        })
                                        .text_color(if selected {
                                            rgb(0xffffff)
                                        } else {
                                            rgb(0xcbd5e1)
                                        })
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.selected_queue = Some(name.clone());
                                            cx.notify();
                                        }))
                                        .child(format!("{} ({tag})", q.name))
                                })),
                        ),
                ),
            )
            .child(
                card("Print Settings").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        // Copies + Fit to page
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(div().text_xs().text_color(rgb(0x94a3b8)).child("Copies:"))
                                        .child(
                                            div()
                                                .id("copies-dec")
                                                .px_2()
                                                .py_1()
                                                .rounded_md()
                                                .bg(rgb(0x232836))
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(rgb(0xf8fafc))
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    if app.copies > 1 {
                                                        app.copies -= 1;
                                                        cx.notify();
                                                    }
                                                }))
                                                .child("-"),
                                        )
                                        .child(
                                            div()
                                                .px_2()
                                                .text_sm()
                                                .text_color(rgb(0xf8fafc))
                                                .child(self.copies.to_string()),
                                        )
                                        .child(
                                            div()
                                                .id("copies-inc")
                                                .px_2()
                                                .py_1()
                                                .rounded_md()
                                                .bg(rgb(0x232836))
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(rgb(0xf8fafc))
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    if app.copies < 99 {
                                                        app.copies += 1;
                                                        cx.notify();
                                                    }
                                                }))
                                                .child("+"),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("toggle-fit")
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .text_xs()
                                        .bg(if self.fit_to_page {
                                            rgb(0x123524)
                                        } else {
                                            rgb(0x232836)
                                        })
                                        .text_color(if self.fit_to_page {
                                            rgb(0x4ade80)
                                        } else {
                                            rgb(0x94a3b8)
                                        })
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.fit_to_page = !app.fit_to_page;
                                            cx.notify();
                                        }))
                                        .child(if self.fit_to_page {
                                            "Fit to Page: ON"
                                        } else {
                                            "Fit to Page: OFF"
                                        }),
                                ),
                        )
                        // Paper size
                        .child(option_row(
                            "Paper:",
                            &[("A4", "A4"), ("Letter", "Letter"), ("4x6", "4x6 Photo")],
                            self.paper_size,
                            cx,
                            |app, val| app.paper_size = val,
                        ))
                        // Color mode
                        .child(option_row(
                            "Color:",
                            &[("RGB", "Color"), ("Gray", "Grayscale")],
                            self.color_mode,
                            cx,
                            |app, val| app.color_mode = val,
                        ))
                        // Quality
                        .child(option_row(
                            "Quality:",
                            &[("3", "Draft"), ("4", "Normal"), ("5", "High")],
                            self.quality,
                            cx,
                            |app, val| app.quality = val,
                        ))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .pt_1()
                                .child(
                                    div()
                                        .id("btn-print-now")
                                        .px_5()
                                        .py_2()
                                        .rounded_md()
                                        .bg(rgb(0x16a34a))
                                        .hover(|s| s.bg(rgb(0x15803d)))
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.submit_print(cx);
                                        }))
                                        .child(if self.is_printing {
                                            "Sending Print Job..."
                                        } else {
                                            "Print Wirelessly"
                                        }),
                                ),
                        ),
                ),
            )
            .child(
                card("Active Print Jobs").child(
                    if self.active_jobs.is_empty() {
                        div()
                            .text_xs()
                            .text_color(rgb(0x94a3b8))
                            .child("No active print jobs in queue.")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(self.active_jobs.iter().map(|job| {
                                let job_id = job.id.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .p_2()
                                    .rounded_md()
                                    .bg(rgb(0x12151c))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0xe2e8f0))
                                            .child(job.raw_line.clone()),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("cancel-{}", job.id)))
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgb(0x7f1d1d))
                                            .hover(|s| s.bg(rgb(0x991b1b)))
                                            .text_xs()
                                            .text_color(rgb(0xfecaca))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.cancel_job(job_id.clone(), cx);
                                            }))
                                            .child("Cancel"),
                                    )
                            }))
                            .into_any_element()
                    },
                ),
            )
    }

    fn render_scan(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap_4()
            .size_full()
            // Left controls column
            .child(
                div()
                    .w(px(360.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        card("Scanner & Options").child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x94a3b8))
                                                .child("SANE Device:"),
                                        )
                                        .when(self.scanners.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0xfbbf24))
                                                    .child("No SANE device found. Use ScanGear MP2 below for Wi-Fi scanning."),
                                            )
                                        })
                                        .children(self.scanners.iter().map(|s| {
                                            let selected = self.selected_scanner.as_deref()
                                                == Some(s.device_id.as_str());
                                            let dev = s.device_id.clone();
                                            div()
                                                .id(SharedString::from(format!("sc-{}", s.device_id)))
                                                .p_2()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(if selected {
                                                    rgb(0x1d4ed8)
                                                } else {
                                                    rgb(0x12151c)
                                                })
                                                .text_xs()
                                                .text_color(rgb(0xf1f5f9))
                                                .on_click(cx.listener(move |app, _, _, cx| {
                                                    app.selected_scanner = Some(dev.clone());
                                                    cx.notify();
                                                }))
                                                .child(s.description.clone())
                                        })),
                                )
                                // DPI
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(div().text_xs().text_color(rgb(0x94a3b8)).child("DPI:"))
                                        .children([75_u32, 150, 300, 600].into_iter().map(|dpi| {
                                            let active = self.scan_dpi == dpi;
                                            div()
                                                .id(SharedString::from(format!("dpi-{dpi}")))
                                                .px_2p5()
                                                .py_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .text_xs()
                                                .bg(if active {
                                                    rgb(0x2563eb)
                                                } else {
                                                    rgb(0x1e222d)
                                                })
                                                .text_color(rgb(0xf8fafc))
                                                .on_click(cx.listener(move |app, _, _, cx| {
                                                    app.scan_dpi = dpi;
                                                    cx.notify();
                                                }))
                                                .child(dpi.to_string())
                                        })),
                                )
                                // Mode
                                .child(option_row(
                                    "Mode:",
                                    &[("Color", "Color"), ("Gray", "Gray"), ("Lineart", "B&W")],
                                    self.scan_mode,
                                    cx,
                                    |app, val| app.scan_mode = val,
                                ))
                                // Format
                                .child(option_row(
                                    "Format:",
                                    &[("png", "PNG"), ("jpeg", "JPEG"), ("tiff", "TIFF")],
                                    self.scan_format,
                                    cx,
                                    |app, val| app.scan_format = val,
                                ))
                                // Output folder
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .p_2()
                                        .rounded_md()
                                        .bg(rgb(0x12151c))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0xcbd5e1))
                                                .child(format!(
                                                    "Save to: {}",
                                                    self.scan_output_dir.display()
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("btn-scan-folder")
                                                .px_2()
                                                .py_1()
                                                .rounded_md()
                                                .bg(rgb(0x232836))
                                                .text_xs()
                                                .text_color(rgb(0x93c5fd))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    app.pick_scan_folder(cx);
                                                }))
                                                .child("Change"),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-scan-now")
                                        .w_full()
                                        .py_2()
                                        .rounded_md()
                                        .bg(rgb(0x2563eb))
                                        .hover(|s| s.bg(rgb(0x1d4ed8)))
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .text_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.start_scan(cx);
                                        }))
                                        .child(if self.is_scanning {
                                            "Scanning..."
                                        } else {
                                            "Scan Document"
                                        }),
                                )
                                .when(self.has_scangearmp2, |d| {
                                    d.child(
                                        div()
                                            .id("btn-scangear-tab")
                                            .w_full()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(rgb(0x232836))
                                            .hover(|s| s.bg(rgb(0x2e3547)))
                                            .text_xs()
                                            .text_color(rgb(0x93c5fd))
                                            .text_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                match printer::launch_scangearmp2() {
                                                    Ok(m) => app.set_status(m, StatusKind::Success),
                                                    Err(e) => app.set_status(e, StatusKind::Error),
                                                }
                                                cx.notify();
                                            }))
                                            .child("Open Canon ScanGear MP2 (Wi-Fi)"),
                                    )
                                }),
                        ),
                    ),
            )
            // Right preview column
            .child(
                div().flex_1().child(
                    card("Scan Preview").child(
                        if let Some(path) = &self.last_scanned_file {
                            let path_str = path.display().to_string();
                            let dir_str = self.scan_output_dir.display().to_string();
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .h(px(360.0))
                                        .w_full()
                                        .rounded_md()
                                        .bg(rgb(0x0d1017))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .overflow_hidden()
                                        .child(
                                            img(path.clone())
                                                .size_full()
                                                .object_fit(ObjectFit::Contain),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x94a3b8))
                                                .child(path_str.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .id("btn-open-scan")
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_md()
                                                        .bg(rgb(0x232836))
                                                        .text_xs()
                                                        .text_color(rgb(0xf8fafc))
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(move |app, _, _, cx| {
                                                            if let Err(e) =
                                                                printer::open_with_system(&path_str)
                                                            {
                                                                app.set_status(e, StatusKind::Error);
                                                                cx.notify();
                                                            }
                                                        }))
                                                        .child("Open File"),
                                                )
                                                .child(
                                                    div()
                                                        .id("btn-open-folder")
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_md()
                                                        .bg(rgb(0x232836))
                                                        .text_xs()
                                                        .text_color(rgb(0x93c5fd))
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(move |app, _, _, cx| {
                                                            if let Err(e) =
                                                                printer::open_with_system(&dir_str)
                                                            {
                                                                app.set_status(e, StatusKind::Error);
                                                                cx.notify();
                                                            }
                                                        }))
                                                        .child("Open Folder"),
                                                ),
                                        ),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .h(px(360.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .text_color(rgb(0x64748b))
                                .child("Scanned documents will preview here.")
                                .into_any_element()
                        },
                    ),
                ),
            )
    }

    fn render_footer(&self) -> impl IntoElement {
        let color = match self.status_kind {
            StatusKind::Info => rgb(0x94a3b8),
            StatusKind::Success => rgb(0x4ade80),
            StatusKind::Error => rgb(0xf87171),
        };
        div()
            .px_5()
            .py_2()
            .bg(rgb(0x13161e))
            .border_t_1()
            .border_color(rgb(0x262b38))
            .text_xs()
            .text_color(color)
            .child(self.status_message.clone())
    }
}

impl Render for CanonStudioApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tab {
            ActiveTab::Overview => self.render_overview(cx).into_any_element(),
            ActiveTab::Print => self.render_print(cx).into_any_element(),
            ActiveTab::Scan => self.render_scan(cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0f1117))
            .text_color(rgb(0xf8fafc))
            .child(self.render_header(cx))
            .child(
                div()
                    .flex_1()
                    .p_5()
                    .overflow_hidden()
                    .child(content),
            )
            .child(self.render_footer())
    }
}

fn card(title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(rgb(0x181c26))
        .border_1()
        .border_color(rgb(0x262c3a))
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(0xe2e8f0))
                .child(title),
        )
}

fn pill(text: &'static str, bg: gpui::Rgba, fg: gpui::Rgba) -> gpui::Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .text_xs()
        .text_color(fg)
        .child(text)
}

fn option_row(
    label: &'static str,
    options: &[(&'static str, &'static str)],
    current: &'static str,
    cx: &mut Context<CanonStudioApp>,
    on_select: fn(&mut CanonStudioApp, &'static str),
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().text_xs().text_color(rgb(0x94a3b8)).child(label))
        .children(options.iter().map(|&(val, display)| {
            let active = current == val;
            div()
                .id(SharedString::from(format!("opt-{label}-{val}")))
                .px_2p5()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_xs()
                .bg(if active { rgb(0x2563eb) } else { rgb(0x1e222d) })
                .text_color(if active { rgb(0xffffff) } else { rgb(0xcbd5e1) })
                .on_click(cx.listener(move |app, _, _, cx| {
                    on_select(app, val);
                    cx.notify();
                }))
                .child(display)
        }))
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(980.0), px(680.0)), cx);
        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Canon E470 Wireless Studio".into()),
                    ..Default::default()
                }),
                app_id: Some("canon-e470-studio".into()),
                ..Default::default()
            },
            |_, cx| cx.new(CanonStudioApp::new),
        );
        cx.spawn(async move |_| {
            if let Err(err) = open_task.await {
                eprintln!("[canon-e470-studio] Failed to open window: {err:?}");
            }
        })
        .detach();
        cx.activate(true);
    });
}
