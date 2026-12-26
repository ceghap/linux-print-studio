mod printer;

use std::path::PathBuf;

use gpui::{
    App, Bounds, Context, ObjectFit, ScrollHandle, SharedString, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, img, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use printer::{
    CupsQueue, DependencyStatus, DiscoverySnapshot, NetworkPrinter, PrintJob, PrintPreview,
    PrintRequest, SaneScanner, ScanRequest,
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

struct PrintStudioApp {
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
    print_preview: Option<PrintPreview>,
    is_loading_preview: bool,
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
    scroll_handle: ScrollHandle,
    open_dropdown: Option<&'static str>,
}

impl PrintStudioApp {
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
            print_preview: None,
            is_loading_preview: false,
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

            status_message: "Scanning local network for wireless printers...".into(),
            status_kind: StatusKind::Info,
            scroll_handle: ScrollHandle::new(),
            open_dropdown: None,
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
                .or_else(|| self.cups_queues.iter().find(|q| q.is_wireless))
                .or_else(|| self.cups_queues.first())
                .map(|q| q.name.clone());
        }

        // Auto-select first SANE scanner
        if self.selected_scanner.as_ref().is_none_or(|s| {
            !self.scanners.iter().any(|item| &item.device_id == s)
        }) {
            self.selected_scanner = self
                .scanners
                .first()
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

    fn setup_wireless_cups(&mut self, printer: NetworkPrinter, cx: &mut Context<Self>) {
        if self.is_setting_up_cups {
            return;
        }
        let queue_name = printer::suggested_queue_name(&printer.name);
        self.is_setting_up_cups = true;
        self.set_status(
            format!("Configuring wireless CUPS queue '{queue_name}' at {}...", printer.ip),
            StatusKind::Info,
        );
        cx.notify();

        let queue_for_select = queue_name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    printer::setup_wireless_cups_queue(
                        &printer.ip,
                        &queue_name,
                        &printer.name,
                        printer.ipp_path.as_deref(),
                        printer.is_canon_chmp,
                    )
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.is_setting_up_cups = false;
                match result {
                    Ok(msg) => {
                        app.selected_queue = Some(queue_for_select);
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
                        .add_filter(
                            "Printable Files",
                            &[
                                "pdf", "doc", "docx", "odt", "rtf", "png", "jpg", "jpeg", "webp",
                                "txt", "md",
                            ],
                        )
                        .add_filter("All Files", &["*"])
                        .pick_file()
                })
                .await;

            if let Some(path) = picked {
                let preview_path = path.clone();
                let _ = this.update(cx, |app, cx| {
                    app.set_status(
                        format!("Selected file: {}", path.display()),
                        StatusKind::Info,
                    );
                    app.selected_file = Some(path);
                    app.print_preview = None;
                    app.is_loading_preview = true;
                    cx.notify();
                });

                let preview = cx
                    .background_executor()
                    .spawn(async move { printer::prepare_print_preview(&preview_path) })
                    .await;

                let _ = this.update(cx, |app, cx| {
                    app.print_preview = Some(preview);
                    app.is_loading_preview = false;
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
            file_stem: "scan".to_string(),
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
        let is_online = online_printer.is_some();
        let badge_bg = if is_online {
            rgb(0xe6f4ea)
        } else {
            rgb(0xfef2f2)
        };
        let badge_border = if is_online {
            rgb(0xbce3c7)
        } else {
            rgb(0xfecaca)
        };
        let dot_color = if is_online {
            rgb(0x16a34a)
        } else if self.is_discovering {
            rgb(0xd97706)
        } else {
            rgb(0xdc2626)
        };
        let badge_fg = if is_online {
            rgb(0x186a3b)
        } else {
            rgb(0x991b1b)
        };
        let badge_text = if let Some(p) = online_printer {
            format!("Wi-Fi Online • {}", p.ip)
        } else if self.is_discovering {
            "Searching Wi-Fi…".to_string()
        } else {
            "No Wi-Fi Printer".to_string()
        };

        let admin_url = online_printer
            .map(|p| p.admin_url.clone())
            .unwrap_or_else(|| format!("http://{}/", self.manual_ip));

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_5()
            .py_2p5()
            .bg(rgb(0xffffff))
            .border_b_1()
            .border_color(rgb(0xe4e4e0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        img(std::sync::Arc::new(gpui::Image::from_bytes(
                            gpui::ImageFormat::Svg,
                            include_bytes!("../assets/print-studio.svg").to_vec(),
                        )))
                        .w(px(30.0))
                        .h(px(30.0))
                        .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0x18181b))
                            .child("Print Studio"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(badge_bg)
                            .border_1()
                            .border_color(badge_border)
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(badge_fg)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_color))
                            .child(badge_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_1()
                    .rounded_lg()
                    .bg(rgb(0xeeeeea))
                    .border_1()
                    .border_color(rgb(0xe2e2dd))
                    .child(self.tab_button("Overview", ActiveTab::Overview, cx))
                    .child(self.tab_button("Print", ActiveTab::Print, cx))
                    .child(self.tab_button("Scan", ActiveTab::Scan, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("btn-refresh")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(0xdcdcd6))
                            .hover(|s| s.bg(rgb(0xf4f4f1)))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(0x18181b))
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
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(0xdcdcd6))
                            .hover(|s| s.bg(rgb(0xf4f4f1)))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(0x18181b))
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
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .when(active, |d| {
                d.bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(0xdcdcd6))
                    .text_color(rgb(0x18181b))
            })
            .when(!active, |d| {
                d.text_color(rgb(0x52525b))
                    .hover(|s| s.text_color(rgb(0x18181b)))
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.tab = tab;
                app.open_dropdown = None;
                app.scroll_handle.set_offset(point(px(0.0), px(0.0)));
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
                card("Wireless Printer Discovery").child(
                    if self.network_printers.is_empty() {
                        div()
                            .text_sm()
                            .text_color(rgb(0x71717a))
                            .child("No wireless printers found via mDNS yet. Ensure your printer is on the same Wi-Fi and click Refresh.")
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
                                let printer_for_setup = p.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(rgb(0xf8f8f6))
                                    .border_1()
                                    .border_color(rgb(0xe4e4e0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0x18181b))
                                                    .child(format!("{} ({})", p.name, p.ip)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x71717a))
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
                                            .when(has_wireless_queue, |d| {
                                                d.bg(rgb(0xffffff))
                                                    .border_1()
                                                    .border_color(rgb(0xd4d4d0))
                                                    .hover(|s| s.bg(rgb(0xf4f4f1)))
                                                    .text_color(rgb(0x18181b))
                                            })
                                            .when(!has_wireless_queue, |d| {
                                                d.bg(rgb(0x165b31))
                                                    .hover(|s| s.bg(rgb(0x104726)))
                                                    .text_color(rgb(0xffffff))
                                            })
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.setup_wireless_cups(
                                                    printer_for_setup.clone(),
                                                    cx,
                                                );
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
                                    .text_color(rgb(0x71717a))
                                    .child("No CUPS queues found."),
                            )
                        })
                        .children(self.cups_queues.iter().map(|q| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .p_2p5()
                                .rounded_lg()
                                .bg(rgb(0xf8f8f6))
                                .border_1()
                                .border_color(rgb(0xe4e4e0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(0x18181b))
                                                .child(q.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x71717a))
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
                                                rgb(0xe0f2fe)
                                            } else {
                                                rgb(0xeeeeea)
                                            },
                                            if q.is_wireless {
                                                rgb(0x0369a1)
                                            } else {
                                                rgb(0x52525b)
                                            },
                                        ))
                                        .child(pill(
                                            if q.accepting { "Ready" } else { "Paused/Unplugged" },
                                            if q.accepting {
                                                rgb(0xe6f4ea)
                                            } else {
                                                rgb(0xfef3c7)
                                            },
                                            if q.accepting {
                                                rgb(0x186a3b)
                                            } else {
                                                rgb(0xb45309)
                                            },
                                        )),
                                )
                        }))
                        .when(!has_wireless_queue, |d| {
                            let fallback_printer = self
                                .primary_online_printer()
                                .cloned()
                                .unwrap_or_else(|| NetworkPrinter {
                                    name: format!("Wireless Printer ({setup_ip})"),
                                    ip: setup_ip.clone(),
                                    hostname: setup_ip.clone(),
                                    port: 631,
                                    admin_url: format!("http://{setup_ip}/"),
                                    chmp_url: None,
                                    ipp_path: Some("ipp/print".to_string()),
                                    is_canon_chmp: false,
                                    online: true,
                                    open_ports: vec![631],
                                });
                            d.child(
                                div()
                                    .mt_2()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .p_2p5()
                                    .rounded_lg()
                                    .bg(rgb(0xe6f4ea))
                                    .border_1()
                                    .border_color(rgb(0xbce3c7))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x186a3b))
                                            .child("Tip: Add a wireless CUPS queue to print over Wi-Fi without USB."),
                                    )
                                    .child(
                                        div()
                                            .id("btn-quick-setup")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgb(0x165b31))
                                            .hover(|s| s.bg(rgb(0x104726)))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0xffffff))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.setup_wireless_cups(
                                                    fallback_printer.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child("Add Wireless Queue"),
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
                                    .text_color(rgb(0x71717a))
                                    .child("No SANE scanners detected right now."),
                            )
                        })
                        .children(self.scanners.iter().map(|s| {
                            div()
                                .p_2p5()
                                .rounded_lg()
                                .bg(rgb(0xf8f8f6))
                                .border_1()
                                .border_color(rgb(0xe4e4e0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(0x18181b))
                                        .child(s.description.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x71717a))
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
                                    .rounded_lg()
                                    .bg(rgb(0xf8f8f6))
                                    .border_1()
                                    .border_color(rgb(0xe4e4e0))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x52525b))
                                            .child("Canon ScanGear MP2 is installed (supports Canon CHMP wireless scanning)."),
                                    )
                                    .child(
                                        div()
                                            .id("btn-scangear-overview")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgb(0xffffff))
                                            .border_1()
                                            .border_color(rgb(0xd4d4d0))
                                            .hover(|s| s.bg(rgb(0xf4f4f1)))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x18181b))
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
                                    .text_color(rgb(0x71717a))
                                    .child("Checking installed Linux printing & scanning tools..."),
                            )
                        })
                        .children(self.dependencies.iter().map(|dep| {
                            let (badge_label, badge_bg, badge_fg) = if dep.available {
                                ("Installed", rgb(0xe6f4ea), rgb(0x186a3b))
                            } else if dep.required {
                                ("Missing", rgb(0xfee2e2), rgb(0xb91c1c))
                            } else {
                                ("Optional", rgb(0xeeeeea), rgb(0x52525b))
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
                                .rounded_lg()
                                .bg(rgb(0xf8f8f6))
                                .border_1()
                                .border_color(rgb(0xe4e4e0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(0x18181b))
                                                .child(dep.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(if dep.available {
                                                    rgb(0x71717a)
                                                } else if dep.required {
                                                    rgb(0xb91c1c)
                                                } else {
                                                    rgb(0x71717a)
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
                                        .rounded_lg()
                                        .bg(rgb(0xfef2f2))
                                        .border_1()
                                        .border_color(rgb(0xfecaca))
                                        .text_xs()
                                        .text_color(rgb(0x991b1b))
                                        .child("Some required tools are missing. Run ./scripts/install-deps.sh (or see README.md) to install dependencies for your Linux distro."),
                                )
                            },
                        ),
                ),
            )
    }

    fn render_select_row(
        &self,
        id: &'static str,
        label: &'static str,
        options: &[(&'static str, &'static str)],
        current: &'static str,
        cx: &mut Context<Self>,
        on_select: fn(&mut PrintStudioApp, &'static str),
    ) -> impl IntoElement {
        let current_label = options
            .iter()
            .find(|&&(val, _)| val == current)
            .map(|&(_, display)| display)
            .unwrap_or(current);
        let is_open = self.open_dropdown == Some(id);

        div()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(0x27272a))
                    .child(label),
            )
            .child(
                div()
                    .relative()
                    .w(px(176.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("dd-{id}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(if is_open {
                                rgb(0x165b31)
                            } else {
                                rgb(0xd4d4d0)
                            })
                            .hover(|s| s.bg(rgb(0xf8f8f6)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.open_dropdown = if app.open_dropdown == Some(id) {
                                    None
                                } else {
                                    Some(id)
                                };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x18181b))
                                    .child(current_label),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x71717a))
                                    .child("▾"),
                            ),
                    )
                    .when(is_open, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("dd-menu-{id}")))
                                .absolute()
                                .top(px(34.0))
                                .left_0()
                                .right_0()
                                .rounded_md()
                                .bg(rgb(0xffffff))
                                .border_1()
                                .border_color(rgb(0xd4d4d0))
                                .shadow_md()
                                .py_1()
                                .children(options.iter().map(|&(val, display)| {
                                    let active = val == current;
                                    div()
                                        .id(SharedString::from(format!("dd-opt-{id}-{val}")))
                                        .px_3()
                                        .py_1p5()
                                        .cursor_pointer()
                                        .text_xs()
                                        .bg(if active {
                                            rgb(0xe6f4ea)
                                        } else {
                                            rgb(0xffffff)
                                        })
                                        .text_color(if active {
                                            rgb(0x186a3b)
                                        } else {
                                            rgb(0x18181b)
                                        })
                                        .hover(|s| s.bg(rgb(0xf4f4f1)))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            on_select(app, val);
                                            app.open_dropdown = None;
                                            cx.notify();
                                        }))
                                        .child(display)
                                })),
                        )
                    }),
            )
    }

    fn render_print(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let file_label = self
            .selected_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "No file selected (PDF, DOCX, PNG, JPG, TXT)".to_string());
        let file_meta = self
            .selected_file
            .as_ref()
            .map(|p| printer::describe_selected_file(p))
            .unwrap_or_else(|| "Choose a document or image to preview and print".to_string());
        let file_name = self
            .selected_file
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("No file")
            .to_string();

        let paper_display = match self.paper_size {
            "A4" => "A4 (210 × 297 mm)",
            "Letter" => "Letter (8.5 × 11 in)",
            "4x6" => "4×6 Photo",
            other => other,
        };
        let target_ip = self
            .primary_online_printer()
            .map(|p| p.ip.clone())
            .unwrap_or_else(|| self.manual_ip.clone());
        let target_queue = self
            .selected_queue
            .clone()
            .unwrap_or_else(|| "None selected".to_string());

        div()
            .flex()
            .flex_col()
            .gap_4()
            // Top Document + Target CUPS Queue Card
            .child(
                div()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(0xe4e4e0))
                    .flex()
                    .gap_4()
                    // Left: DOCUMENT
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0x71717a))
                                    .child("DOCUMENT"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .p_2p5()
                                    .rounded_lg()
                                    .bg(rgb(0xf8f8f6))
                                    .border_1()
                                    .border_color(rgb(0xe4e4e0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(if self.selected_file.is_some() {
                                                        rgb(0x18181b)
                                                    } else {
                                                        rgb(0x71717a)
                                                    })
                                                    .overflow_hidden()
                                                    .child(file_label),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x71717a))
                                                    .child(file_meta),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-pick-file")
                                            .flex_shrink_0()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(rgb(0xffffff))
                                            .border_1()
                                            .border_color(rgb(0xd4d4d0))
                                            .hover(|s| s.bg(rgb(0xf4f4f1)))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x18181b))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.pick_print_file(cx);
                                            }))
                                            .child("Choose File…"),
                                    ),
                            ),
                    )
                    // Right: TARGET CUPS QUEUE
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0x71717a))
                                    .child("TARGET CUPS QUEUE"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .when(self.cups_queues.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_1()
                                                .p_2p5()
                                                .rounded_lg()
                                                .bg(rgb(0xf8f8f6))
                                                .border_1()
                                                .border_color(rgb(0xe4e4e0))
                                                .text_xs()
                                                .text_color(rgb(0x71717a))
                                                .child("No CUPS queues found. Configure one in Overview."),
                                        )
                                    })
                                    .children(self.cups_queues.iter().map(|q| {
                                        let selected =
                                            self.selected_queue.as_deref() == Some(q.name.as_str());
                                        let name = q.name.clone();
                                        let conn = if q.is_wireless { "Wi-Fi" } else { "USB" };
                                        let state = if q.accepting { "Ready" } else { "Paused" };
                                        let dot = if q.accepting {
                                            rgb(0x16a34a)
                                        } else {
                                            rgb(0xc27803)
                                        };
                                        let sub_color = if !q.accepting {
                                            rgb(0xb45309)
                                        } else if q.is_wireless {
                                            rgb(0x0284c7)
                                        } else {
                                            rgb(0x52525b)
                                        };

                                        div()
                                            .id(SharedString::from(format!("q-{}", q.name)))
                                            .flex_1()
                                            .min_w_0()
                                            .p_2p5()
                                            .rounded_lg()
                                            .cursor_pointer()
                                            .bg(if selected {
                                                rgb(0xffffff)
                                            } else {
                                                rgb(0xf8f8f6)
                                            })
                                            .when(selected, |d| {
                                                d.border_2().border_color(rgb(0x165b31))
                                            })
                                            .when(!selected, |d| {
                                                d.border_1()
                                                    .border_color(rgb(0xe4e4e0))
                                                    .hover(|s| s.bg(rgb(0xf2f2ef)))
                                            })
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.selected_queue = Some(name.clone());
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(rgb(0x18181b))
                                                            .overflow_hidden()
                                                            .child(q.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(7.0))
                                                            .h(px(7.0))
                                                            .rounded_full()
                                                            .bg(dot),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .mt_0p5()
                                                    .text_xs()
                                                    .text_color(sub_color)
                                                    .child(format!("{conn} • {state}")),
                                            )
                                    })),
                            ),
                    ),
            )
            // Middle Split: File Preview (left) + Print Settings (right)
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    // Left: File Preview Card
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p_4()
                            .rounded_xl()
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(0xe4e4e0))
                            .flex()
                            .flex_col()
                            .gap_3()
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
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0x18181b))
                                                    .child("File Preview"),
                                            )
                                            .when(self.selected_file.is_some(), |d| {
                                                d.child(
                                                    div()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(rgb(0xefece6))
                                                        .text_xs()
                                                        .text_color(rgb(0x52525b))
                                                        .child(file_name.clone()),
                                                )
                                            }),
                                    )
                                    .when_some(self.selected_file.clone(), |d, path_for_open| {
                                        d.child(
                                            div()
                                                .id("btn-open-print-file")
                                                .px_2p5()
                                                .py_1()
                                                .rounded_md()
                                                .bg(rgb(0xffffff))
                                                .border_1()
                                                .border_color(rgb(0xd4d4d0))
                                                .hover(|s| s.bg(rgb(0xf4f4f1)))
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(0x18181b))
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |app, _, _, cx| {
                                                    if let Err(e) = printer::open_with_system(
                                                        &path_for_open.to_string_lossy(),
                                                    ) {
                                                        app.set_status(e, StatusKind::Error);
                                                        cx.notify();
                                                    }
                                                }))
                                                .child("Open in Viewer"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_h(px(340.0))
                                    .rounded_lg()
                                    .bg(rgb(0xf3f3f0))
                                    .border_1()
                                    .border_color(rgb(0xe6e6e2))
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_2p5()
                                    .child(if self.selected_file.is_none() {
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x71717a))
                                            .child("Select a PDF, Office document, image, or text file to preview here.")
                                            .into_any_element()
                                    } else if self.is_loading_preview {
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x71717a))
                                            .child("Generating preview...")
                                            .into_any_element()
                                    } else {
                                        match &self.print_preview {
                                            Some(PrintPreview::Image(img_path)) => div()
                                                .p_2()
                                                .rounded_md()
                                                .bg(rgb(0xffffff))
                                                .border_1()
                                                .border_color(rgb(0xdcdcd6))
                                                .shadow_sm()
                                                .child(
                                                    img(img_path.clone())
                                                        .max_h(px(300.0))
                                                        .max_w(px(460.0))
                                                        .object_fit(ObjectFit::Contain),
                                                )
                                                .into_any_element(),
                                            Some(PrintPreview::Text(snippet)) => div()
                                                .w_full()
                                                .p_3()
                                                .rounded_md()
                                                .bg(rgb(0xffffff))
                                                .border_1()
                                                .border_color(rgb(0xdcdcd6))
                                                .text_xs()
                                                .text_color(rgb(0x27272a))
                                                .child(snippet.clone())
                                                .into_any_element(),
                                            Some(PrintPreview::Unsupported(msg)) => div()
                                                .p_4()
                                                .text_xs()
                                                .text_color(rgb(0x52525b))
                                                .child(msg.clone())
                                                .into_any_element(),
                                            None => div()
                                                .text_xs()
                                                .text_color(rgb(0x71717a))
                                                .child("No preview available.")
                                                .into_any_element(),
                                        }
                                    })
                                    .when(self.selected_file.is_some(), |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x71717a))
                                                .child(format!(
                                                    "{paper_display} • {}",
                                                    if self.fit_to_page {
                                                        "Fit to Page"
                                                    } else {
                                                        "Actual Size"
                                                    }
                                                )),
                                        )
                                    }),
                            ),
                    )
                    // Right: Print Settings Card
                    .child(
                        div()
                            .w(px(350.0))
                            .p_4()
                            .rounded_xl()
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(0xe4e4e0))
                            .flex()
                            .flex_col()
                            .gap_3p5()
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0x18181b))
                                                    .child("Print Settings"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x71717a))
                                                    .child("Configure paper, color, and spooler quality"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(rgb(0xefece6))
                                            .text_xs()
                                            .text_color(rgb(0x52525b))
                                            .child("CUPS IPP"),
                                    ),
                            )
                            // Copies stepper
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x27272a))
                                            .child("Copies"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .rounded_md()
                                            .bg(rgb(0xf8f8f6))
                                            .border_1()
                                            .border_color(rgb(0xd4d4d0))
                                            .child(
                                                div()
                                                    .id("copies-dec")
                                                    .px_2p5()
                                                    .py_1()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(0xeeeeea)))
                                                    .text_sm()
                                                    .text_color(rgb(0x18181b))
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        if app.copies > 1 {
                                                            app.copies -= 1;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child("−"),
                                            )
                                            .child(
                                                div()
                                                    .px_3()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(0x18181b))
                                                    .child(self.copies.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .id("copies-inc")
                                                    .px_2p5()
                                                    .py_1()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(0xeeeeea)))
                                                    .text_sm()
                                                    .text_color(rgb(0x18181b))
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        if app.copies < 99 {
                                                            app.copies += 1;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child("+"),
                                            ),
                                    ),
                            )
                            // Paper Size dropdown
                            .child(self.render_select_row(
                                "paper",
                                "Paper Size",
                                &[
                                    ("A4", "A4 (210 × 297 mm)"),
                                    ("Letter", "Letter (8.5 × 11 in)"),
                                    ("4x6", "4×6 Photo"),
                                ],
                                self.paper_size,
                                cx,
                                |app, val| app.paper_size = val,
                            ))
                            // Color Mode dropdown
                            .child(self.render_select_row(
                                "color",
                                "Color Mode",
                                &[("RGB", "Color"), ("Gray", "Grayscale")],
                                self.color_mode,
                                cx,
                                |app, val| app.color_mode = val,
                            ))
                            // Print Quality dropdown
                            .child(self.render_select_row(
                                "quality",
                                "Print Quality",
                                &[("3", "Draft"), ("4", "Normal"), ("5", "High")],
                                self.quality,
                                cx,
                                |app, val| app.quality = val,
                            ))
                            // Fit to Page switch
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pt_1()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(0x27272a))
                                                    .child("Fit to Page"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x71717a))
                                                    .child("Scale document within printable margins"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("toggle-fit")
                                            .w(px(40.0))
                                            .h(px(22.0))
                                            .rounded_full()
                                            .p_0p5()
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .when(self.fit_to_page, |d| {
                                                d.justify_end().bg(rgb(0x165b31))
                                            })
                                            .when(!self.fit_to_page, |d| {
                                                d.justify_start().bg(rgb(0xd4d4d8))
                                            })
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.fit_to_page = !app.fit_to_page;
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .w(px(18.0))
                                                    .h(px(18.0))
                                                    .rounded_full()
                                                    .bg(rgb(0xffffff)),
                                            ),
                                    ),
                            )
                            .child(div().h(px(1.0)).w_full().bg(rgb(0xe4e4e0)))
                            // Primary Print Wirelessly button
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .id("btn-print-now")
                                            .w_full()
                                            .py_2p5()
                                            .rounded_lg()
                                            .bg(rgb(0x165b31))
                                            .hover(|s| s.bg(rgb(0x104726)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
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
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x71717a))
                                            .child(format!("Target: {target_queue} ({target_ip})")),
                                    ),
                            ),
                    ),
            )
            // Bottom: Active Print Jobs Table
            .child(
                div()
                    .rounded_xl()
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(0xe4e4e0))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(rgb(0xe4e4e0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(0x18181b))
                                            .child("Active Print Jobs"),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(rgb(0xeeeeea))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x52525b))
                                            .child(self.active_jobs.len().to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x71717a))
                                    .child("CUPS Spooler Queue"),
                            ),
                    )
                    .child(if self.active_jobs.is_empty() {
                        div()
                            .px_4()
                            .py_5()
                            .text_xs()
                            .text_color(rgb(0x71717a))
                            .child("No active print jobs in queue.")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(0xf8f8f6))
                                    .border_b_1()
                                    .border_color(rgb(0xe4e4e0))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(0x71717a))
                                    .child(div().w(px(180.0)).child("Job ID"))
                                    .child(div().w(px(120.0)).child("Owner"))
                                    .child(div().w(px(90.0)).child("Size"))
                                    .child(div().flex_1().child("Submitted"))
                                    .child(div().w(px(72.0)).text_right().child("Action")),
                            )
                            .children(self.active_jobs.iter().map(|job| {
                                let job_id = job.id.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .px_4()
                                    .py_2p5()
                                    .border_b_1()
                                    .border_color(rgb(0xf0f0ec))
                                    .text_xs()
                                    .child(
                                        div()
                                            .w(px(180.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x18181b))
                                            .child(job.id.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(120.0))
                                            .text_color(rgb(0x52525b))
                                            .child(job.owner.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(90.0))
                                            .text_color(rgb(0x52525b))
                                            .child(job.size_display.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_color(rgb(0x52525b))
                                            .child(job.submitted.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(72.0))
                                            .flex()
                                            .justify_end()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "cancel-{}",
                                                        job.id
                                                    )))
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_md()
                                                    .bg(rgb(0xfee2e2))
                                                    .hover(|s| s.bg(rgb(0xfecaca)))
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(0xb91c1c))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        app.cancel_job(job_id.clone(), cx);
                                                    }))
                                                    .child("Cancel"),
                                            ),
                                    )
                            }))
                            .into_any_element()
                    }),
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
                                                .text_color(rgb(0x52525b))
                                                .child("SANE Device:"),
                                        )
                                        .when(self.scanners.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0xb45309))
                                                    .child("No SANE device found. Use ScanGear MP2 below for Canon Wi-Fi scanning."),
                                            )
                                        })
                                        .children(self.scanners.iter().map(|s| {
                                            let selected = self.selected_scanner.as_deref()
                                                == Some(s.device_id.as_str());
                                            let dev = s.device_id.clone();
                                            div()
                                                .id(SharedString::from(format!("sc-{}", s.device_id)))
                                                .p_2p5()
                                                .rounded_lg()
                                                .cursor_pointer()
                                                .bg(if selected {
                                                    rgb(0xffffff)
                                                } else {
                                                    rgb(0xf8f8f6)
                                                })
                                                .when(selected, |d| {
                                                    d.border_2().border_color(rgb(0x165b31))
                                                })
                                                .when(!selected, |d| {
                                                    d.border_1().border_color(rgb(0xe4e4e0))
                                                })
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(0x18181b))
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
                                        .child(div().text_xs().text_color(rgb(0x52525b)).child("DPI:"))
                                        .children([75_u32, 150, 300, 600].into_iter().map(|dpi| {
                                            let active = self.scan_dpi == dpi;
                                            div()
                                                .id(SharedString::from(format!("dpi-{dpi}")))
                                                .px_2p5()
                                                .py_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .bg(if active {
                                                    rgb(0x165b31)
                                                } else {
                                                    rgb(0xf4f4f1)
                                                })
                                                .text_color(if active {
                                                    rgb(0xffffff)
                                                } else {
                                                    rgb(0x27272a)
                                                })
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
                                        .gap_2()
                                        .p_2p5()
                                        .rounded_lg()
                                        .bg(rgb(0xf8f8f6))
                                        .border_1()
                                        .border_color(rgb(0xe4e4e0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .text_xs()
                                                .text_color(rgb(0x52525b))
                                                .child(format!(
                                                    "Save to: {}",
                                                    self.scan_output_dir.display()
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("btn-scan-folder")
                                                .flex_shrink_0()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_md()
                                                .bg(rgb(0xffffff))
                                                .border_1()
                                                .border_color(rgb(0xd4d4d0))
                                                .hover(|s| s.bg(rgb(0xf4f4f1)))
                                                .text_xs()
                                                .text_color(rgb(0x18181b))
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
                                        .py_2p5()
                                        .rounded_lg()
                                        .bg(rgb(0x165b31))
                                        .hover(|s| s.bg(rgb(0x104726)))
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
                                            .bg(rgb(0xffffff))
                                            .border_1()
                                            .border_color(rgb(0xd4d4d0))
                                            .hover(|s| s.bg(rgb(0xf4f4f1)))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x18181b))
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
                                        .rounded_lg()
                                        .bg(rgb(0xf3f3f0))
                                        .border_1()
                                        .border_color(rgb(0xe6e6e2))
                                        .p_3()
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
                                                .text_color(rgb(0x71717a))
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
                                                        .bg(rgb(0xffffff))
                                                        .border_1()
                                                        .border_color(rgb(0xd4d4d0))
                                                        .hover(|s| s.bg(rgb(0xf4f4f1)))
                                                        .text_xs()
                                                        .text_color(rgb(0x18181b))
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
                                                        .bg(rgb(0xffffff))
                                                        .border_1()
                                                        .border_color(rgb(0xd4d4d0))
                                                        .hover(|s| s.bg(rgb(0xf4f4f1)))
                                                        .text_xs()
                                                        .text_color(rgb(0x18181b))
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
                                .rounded_lg()
                                .bg(rgb(0xf3f3f0))
                                .border_1()
                                .border_color(rgb(0xe6e6e2))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .text_color(rgb(0x71717a))
                                .child("Scanned documents will preview here.")
                                .into_any_element()
                        },
                    ),
                ),
            )
    }

    fn render_scrollbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let max_y = f32::from(self.scroll_handle.max_offset().y);
        let viewport_h = f32::from(self.scroll_handle.bounds().size.height);

        if max_y <= 1.0 || viewport_h <= 1.0 {
            return div().into_any_element();
        }

        let scroll_y = (-f32::from(self.scroll_handle.offset().y)).clamp(0.0, max_y);
        let track_h = (viewport_h - 16.0).max(20.0);
        let total_h = viewport_h + max_y;
        let thumb_h = ((viewport_h / total_h) * track_h).clamp(28.0, track_h);
        let travel = (track_h - thumb_h).max(0.0);
        let thumb_top = (scroll_y / max_y) * travel;
        let handle = self.scroll_handle.clone();
        let top_origin = f32::from(self.scroll_handle.bounds().origin.y) + 8.0;

        div()
            .id("main-scrollbar-track")
            .absolute()
            .top(px(8.0))
            .bottom(px(8.0))
            .right(px(4.0))
            .w(px(6.0))
            .rounded_full()
            .bg(rgb(0xe8e8e4))
            .cursor_pointer()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |_, event: &gpui::MouseDownEvent, _, cx| {
                    let local_y = (f32::from(event.position.y) - top_origin - thumb_h * 0.5)
                        .clamp(0.0, travel.max(1.0));
                    let ratio = if travel > 0.0 { local_y / travel } else { 0.0 };
                    handle.set_offset(point(px(0.0), px(-(ratio * max_y))));
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(thumb_top))
                    .left_0()
                    .w(px(6.0))
                    .h(px(thumb_h))
                    .rounded_full()
                    .bg(rgb(0xb4b4ae)),
            )
            .into_any_element()
    }

    fn render_footer(&self) -> impl IntoElement {
        let color = match self.status_kind {
            StatusKind::Info => rgb(0x52525b),
            StatusKind::Success => rgb(0x186a3b),
            StatusKind::Error => rgb(0xb91c1c),
        };
        let right_text = match self.tab {
            ActiveTab::Print => self
                .selected_file
                .as_ref()
                .map(|p| format!("Selected file: {}", p.display()))
                .unwrap_or_default(),
            ActiveTab::Scan => format!("Scan folder: {}", self.scan_output_dir.display()),
            ActiveTab::Overview => String::new(),
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_5()
            .py_2()
            .bg(rgb(0xffffff))
            .border_t_1()
            .border_color(rgb(0xe4e4e0))
            .text_xs()
            .child(div().text_color(color).child(self.status_message.clone()))
            .when(!right_text.is_empty(), |d| {
                d.child(div().text_color(rgb(0x71717a)).child(right_text))
            })
    }
}

impl Render for PrintStudioApp {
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
            .bg(rgb(0xf7f7f5))
            .text_color(rgb(0x18181b))
            .child(self.render_header(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("main-scroll")
                            .size_full()
                            .p_5()
                            .pr_6()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .child(content),
                    )
                    .child(self.render_scrollbar(cx)),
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
        .rounded_xl()
        .bg(rgb(0xffffff))
        .border_1()
        .border_color(rgb(0xe4e4e0))
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(0x18181b))
                .child(title),
        )
}

fn pill(text: &'static str, bg: gpui::Rgba, fg: gpui::Rgba) -> gpui::Div {
    div()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(fg)
        .child(text)
}

fn option_row(
    label: &'static str,
    options: &[(&'static str, &'static str)],
    current: &'static str,
    cx: &mut Context<PrintStudioApp>,
    on_select: fn(&mut PrintStudioApp, &'static str),
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().text_xs().text_color(rgb(0x52525b)).child(label))
        .children(options.iter().map(|&(val, display)| {
            let active = current == val;
            div()
                .id(SharedString::from(format!("opt-{label}-{val}")))
                .px_2p5()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .bg(if active { rgb(0x165b31) } else { rgb(0xf4f4f1) })
                .text_color(if active { rgb(0xffffff) } else { rgb(0x27272a) })
                .on_click(cx.listener(move |app, _, _, cx| {
                    on_select(app, val);
                    cx.notify();
                }))
                .child(display)
        }))
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1140.0), px(860.0)), cx);
        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Print Studio".into()),
                    ..Default::default()
                }),
                app_id: Some("print-studio".into()),
                ..Default::default()
            },
            |_, cx| cx.new(PrintStudioApp::new),
        );
        cx.spawn(async move |_| {
            if let Err(err) = open_task.await {
                eprintln!("[print-studio] Failed to open window: {err:?}");
            }
        })
        .detach();
        cx.activate(true);
    });
}
