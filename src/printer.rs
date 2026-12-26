use std::collections::HashSet;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkPrinter {
    pub name: String,
    pub ip: String,
    pub hostname: String,
    pub port: u16,
    pub admin_url: String,
    pub chmp_url: Option<String>,
    pub ipp_path: Option<String>,
    pub is_canon_chmp: bool,
    pub online: bool,
    pub open_ports: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CupsQueue {
    pub name: String,
    pub uri: String,
    pub status: String,
    pub accepting: bool,
    pub is_wireless: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaneScanner {
    pub device_id: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintJob {
    pub id: String,
    pub owner: String,
    pub size_display: String,
    pub submitted: String,
    pub raw_line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyStatus {
    pub name: String,
    pub available: bool,
    pub required: bool,
    pub purpose: String,
    pub hint: String,
}

#[derive(Clone, Debug)]
pub struct DiscoverySnapshot {
    pub network_printers: Vec<NetworkPrinter>,
    pub cups_queues: Vec<CupsQueue>,
    pub scanners: Vec<SaneScanner>,
    pub has_scangearmp2: bool,
    pub active_jobs: Vec<PrintJob>,
    pub available_ppd: Option<String>,
    pub dependencies: Vec<DependencyStatus>,
}

#[derive(Clone, Debug)]
pub struct PrintRequest {
    pub queue_name: String,
    pub file_path: PathBuf,
    pub copies: u32,
    pub paper_size: String,
    pub color_mode: String,
    pub quality: String,
    pub fit_to_page: bool,
}

#[derive(Clone, Debug)]
pub enum PrintPreview {
    Image(PathBuf),
    Text(String),
    Unsupported(String),
}

#[derive(Clone, Debug)]
pub struct ScanRequest {
    pub device_id: String,
    pub resolution: u32,
    pub mode: String,
    pub format: String,
    pub output_dir: PathBuf,
    pub file_stem: String,
}

/// Discovers network printers via mDNS, CUPS queues, SANE scanners, and active print jobs.
pub fn discover_all(manual_ip: Option<&str>) -> DiscoverySnapshot {
    let mut network_printers = discover_avahi_printers();

    if let Some(ip) = manual_ip.map(str::trim).filter(|s| !s.is_empty()) {
        if !network_printers.iter().any(|p| p.ip == ip) {
            let open_ports = probe_printer_ports(ip);
            let online = !open_ports.is_empty();
            network_printers.push(NetworkPrinter {
                name: format!("Wireless Printer ({ip})"),
                ip: ip.to_string(),
                hostname: ip.to_string(),
                port: if open_ports.contains(&631) { 631 } else { 9100 },
                admin_url: format!("http://{ip}/"),
                chmp_url: None,
                ipp_path: if open_ports.contains(&631) {
                    Some("ipp/print".to_string())
                } else {
                    None
                },
                is_canon_chmp: false,
                online,
                open_ports,
            });
        }
    }

    let cups_queues = list_cups_queues();
    let scanners = list_sane_scanners();
    let has_scangearmp2 = command_exists("scangearmp2");
    let active_jobs = list_print_jobs();
    let available_ppd = find_e470_ppd();
    let dependencies = check_dependencies(has_scangearmp2, available_ppd.is_some());

    DiscoverySnapshot {
        network_printers,
        cups_queues,
        scanners,
        has_scangearmp2,
        active_jobs,
        available_ppd,
        dependencies,
    }
}

fn check_dependencies(has_scangearmp2: bool, has_ppd: bool) -> Vec<DependencyStatus> {
    let cups_ready = command_exists("lp")
        && command_exists("lpstat")
        && command_exists("lpadmin")
        && command_exists("lpinfo")
        && command_exists("cancel");

    vec![
        DependencyStatus {
            name: "Avahi (avahi-browse)".to_string(),
            available: command_exists("avahi-browse"),
            required: true,
            purpose: "mDNS wireless printer discovery".to_string(),
            hint: "Install avahi / avahi-utils and enable avahi-daemon".to_string(),
        },
        DependencyStatus {
            name: "CUPS CLI (lp, lpadmin, lpstat)".to_string(),
            available: cups_ready,
            required: true,
            purpose: "Wireless queue setup and printing".to_string(),
            hint: "Install cups and enable the cups service".to_string(),
        },
        DependencyStatus {
            name: "Canon E470 PPD (Optional)".to_string(),
            available: has_ppd,
            required: false,
            purpose: "Driver for Canon PIXMA E470 (driverless IPP Everywhere works for most other printers)".to_string(),
            hint: "Install cnijfilter2 or gutenprint if using Canon E470".to_string(),
        },
        DependencyStatus {
            name: "SANE (scanimage)".to_string(),
            available: command_exists("scanimage"),
            required: true,
            purpose: "In-app scanning backend (USB & eSCL/AirScan)".to_string(),
            hint: "Install sane / sane-utils (and sane-airscan for Wi-Fi scanning)".to_string(),
        },
        DependencyStatus {
            name: "Poppler (pdftoppm)".to_string(),
            available: command_exists("pdftoppm"),
            required: false,
            purpose: "Inline PDF & Office page-1 preview".to_string(),
            hint: "Install poppler / poppler-utils".to_string(),
        },
        DependencyStatus {
            name: "LibreOffice (Optional)".to_string(),
            available: command_exists("libreoffice") || command_exists("soffice"),
            required: false,
            purpose: "Previewing & printing .doc/.docx/.odt/.xlsx/.pptx files".to_string(),
            hint: "Install libreoffice".to_string(),
        },
        DependencyStatus {
            name: "Canon ScanGear MP2 (Optional)".to_string(),
            available: has_scangearmp2,
            required: false,
            purpose: "Canon CHMP wireless scanning UI".to_string(),
            hint: "Optional: install scangearmp2 from AUR or Canon Linux drivers".to_string(),
        },
        DependencyStatus {
            name: "xdg-open".to_string(),
            available: command_exists("xdg-open"),
            required: false,
            purpose: "Opening printer Web UI and scan folder".to_string(),
            hint: "Install xdg-utils".to_string(),
        },
    ]
}

fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn discover_avahi_printers() -> Vec<NetworkPrinter> {
    let mut printers = Vec::new();
    let mut seen_ips = HashSet::new();

    for service in ["_canon-chmp._tcp", "_ipp._tcp", "_ipps._tcp", "_printer._tcp"] {
        let Ok(output) = Command::new("avahi-browse")
            .args(["-rpt", service])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            // Parseable avahi-browse format: =;iface;proto;name;type;domain;hostname;address;port;txt
            if !line.starts_with("=;") {
                continue;
            }
            let parts: Vec<&str> = line.split(';').collect();
            if parts.len() < 10 {
                continue;
            }
            let proto = parts[2];
            if proto != "IPv4" {
                continue;
            }
            let name = parts[3].replace("\\032", " ");
            let hostname = parts[6].to_string();
            let ip = parts[7].to_string();
            let port = parts[8].parse::<u16>().unwrap_or(631);
            let txt = parts[9];

            if !seen_ips.insert(ip.clone()) {
                continue;
            }

            let open_ports = probe_printer_ports(&ip);
            let is_canon_chmp = service == "_canon-chmp._tcp"
                || txt.to_lowercase().contains("/canon/ij/command1");
            let chmp_url = extract_txt_value(txt, "mpath=").or_else(|| {
                is_canon_chmp.then(|| format!("http://{ip}/canon/ij/command1/port1"))
            });
            let ipp_path = extract_txt_value(txt, "rp=")
                .or_else(|| open_ports.contains(&631).then(|| "ipp/print".to_string()));
            let admin_url = extract_txt_value(txt, "adminurl=")
                .unwrap_or_else(|| format!("http://{ip}/"));

            printers.push(NetworkPrinter {
                name,
                ip,
                hostname,
                port,
                admin_url,
                chmp_url,
                ipp_path,
                is_canon_chmp,
                online: !open_ports.is_empty(),
                open_ports,
            });
        }
    }

    printers
}

fn extract_txt_value(txt: &str, key: &str) -> Option<String> {
    for token in txt.split('"') {
        if let Some(rest) = token.strip_prefix(key) {
            return Some(rest.to_string());
        }
    }
    None
}

pub fn probe_printer_ports(ip: &str) -> Vec<u16> {
    let mut open = Vec::new();
    for port in [80_u16, 443, 515, 631, 9100] {
        let Ok(addr) = format!("{ip}:{port}").parse::<SocketAddr>() else {
            continue;
        };
        if TcpStream::connect_timeout(&addr, Duration::from_millis(450)).is_ok() {
            open.push(port);
        }
    }
    open
}

pub fn list_cups_queues() -> Vec<CupsQueue> {
    let mut queues = Vec::new();
    let Ok(v_out) = Command::new("lpstat").arg("-v").output() else {
        return queues;
    };
    let p_out = Command::new("lpstat").arg("-p").output().ok();
    let a_out = Command::new("lpstat").arg("-a").output().ok();

    let p_text = p_out
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let a_text = a_out
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let v_text = String::from_utf8_lossy(&v_out.stdout);
    for line in v_text.lines() {
        // e.g. "device for E470-series: usb://Canon/..."
        let Some(rest) = line.strip_prefix("device for ") else {
            continue;
        };
        let Some((name, uri)) = rest.split_once(": ") else {
            continue;
        };
        let name = name.trim().to_string();
        let uri = uri.trim().to_string();
        let is_wireless = uri.starts_with("socket://")
            || uri.starts_with("ipp://")
            || uri.starts_with("ipps://")
            || uri.starts_with("lpd://")
            || uri.starts_with("bjnp://")
            || uri.contains("port=net");

        let status = p_text
            .lines()
            .find(|l| l.starts_with(&format!("printer {name} ")))
            .map(|l| l.to_string())
            .unwrap_or_else(|| "Unknown status".to_string());

        let accepting = a_text
            .lines()
            .find(|l| l.starts_with(&format!("{name} ")))
            .map(|l| l.contains("accepting requests") && !l.contains("not accepting"))
            .unwrap_or(false);

        queues.push(CupsQueue {
            name,
            uri,
            status,
            accepting,
            is_wireless,
        });
    }

    queues
}

pub fn list_sane_scanners() -> Vec<SaneScanner> {
    let mut scanners = Vec::new();
    let Ok(output) = Command::new("scanimage").arg("-L").output() else {
        return scanners;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        // device `pixma:04A9180C_B70CD2' is a CANON Canon PIXMA E470 Series multi-function peripheral
        let Some(after_prefix) = line.strip_prefix("device `") else {
            continue;
        };
        let Some((device_id, rest)) = after_prefix.split_once('\'') else {
            continue;
        };
        let description = rest
            .trim()
            .strip_prefix("is a ")
            .unwrap_or(rest.trim())
            .to_string();
        scanners.push(SaneScanner {
            device_id: device_id.to_string(),
            description,
        });
    }
    scanners
}

pub fn list_print_jobs() -> Vec<PrintJob> {
    let Ok(output) = Command::new("lpstat").arg("-o").output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(parse_print_job_line)
        .collect()
}

fn parse_print_job_line(line: &str) -> PrintJob {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let id = parts.first().copied().unwrap_or("").to_string();
    let owner = parts.get(1).copied().unwrap_or("-").to_string();
    let size_display = parts
        .get(2)
        .and_then(|s| s.parse::<u64>().ok())
        .map(format_bytes)
        .unwrap_or_else(|| "-".to_string());
    let submitted = if parts.len() > 3 {
        parts[3..].join(" ")
    } else {
        "-".to_string()
    };
    PrintJob {
        id,
        owner,
        size_display,
        submitted,
        raw_line: line.to_string(),
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", (bytes + 512) / 1024)
    } else {
        format!("{bytes} B")
    }
}

pub fn describe_selected_file(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let kind = match ext.as_str() {
        "pdf" => "PDF Document",
        "png" => "PNG Image",
        "jpg" | "jpeg" => "JPEG Image",
        "webp" => "WebP Image",
        "doc" | "docx" => "Word Document",
        "odt" => "OpenDocument Text",
        "txt" | "md" => "Text Document",
        _ => "Document",
    };
    match std::fs::metadata(path) {
        Ok(meta) => format!("{kind} • {}", format_bytes(meta.len())),
        Err(_) => kind.to_string(),
    }
}

fn find_e470_ppd() -> Option<String> {
    let Ok(output) = Command::new("lpinfo").arg("-m").output() else {
        return None;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fallback = None;
    for line in text.lines() {
        if line.to_lowercase().contains("e470") {
            let model = line.split_whitespace().next()?.to_string();
            if model.contains("canone470") {
                return Some(model);
            }
            if fallback.is_none() {
                fallback = Some(model);
            }
        }
    }
    fallback
}

/// Derives a clean CUPS queue name from a discovered printer name.
pub fn suggested_queue_name(printer_name: &str) -> String {
    let lower = printer_name.to_ascii_lowercase();
    if lower.contains("e470") {
        return "Canon-E470-WiFi".to_string();
    }
    let cleaned: String = printer_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = cleaned
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if trimmed.is_empty() {
        "Wireless-Printer-WiFi".to_string()
    } else {
        format!("{trimmed}-WiFi")
    }
}

/// Adds or updates a wireless CUPS printer queue using IPP Everywhere or a matching PPD over TCP/9100.
pub fn setup_wireless_cups_queue(
    ip: &str,
    queue_name: &str,
    printer_name: &str,
    ipp_path: Option<&str>,
    is_canon_chmp: bool,
) -> Result<String, String> {
    let (uri, model) = if is_canon_chmp || printer_name.to_ascii_lowercase().contains("e470") {
        let ppd = find_e470_ppd()
            .ok_or_else(|| "No Canon E470 PPD driver found in CUPS (lpinfo -m).".to_string())?;
        (format!("socket://{ip}:9100"), ppd)
    } else {
        let rp = ipp_path.unwrap_or("ipp/print").trim_start_matches('/');
        (format!("ipp://{ip}/{rp}"), "everywhere".to_string())
    };

    let desc = if printer_name.trim().is_empty() {
        "Wireless Printer"
    } else {
        printer_name.trim()
    };

    let args = [
        "-p",
        queue_name,
        "-E",
        "-v",
        &uri,
        "-m",
        &model,
        "-L",
        "Wi-Fi",
        "-D",
        desc,
    ];

    let direct = Command::new("lpadmin")
        .args(args)
        .output()
        .map_err(|e| format!("Failed to run lpadmin: {e}"))?;

    if direct.status.success() {
        return Ok(format!(
            "Configured CUPS queue '{queue_name}' -> {uri} ({model})"
        ));
    }

    let stderr = String::from_utf8_lossy(&direct.stderr);
    // Fall back to pkexec if CUPS requires admin authentication
    let elevated = Command::new("pkexec")
        .arg("lpadmin")
        .args(args)
        .output()
        .map_err(|e| format!("lpadmin failed ({stderr}); pkexec failed: {e}"))?;

    if elevated.status.success() {
        Ok(format!(
            "Configured CUPS queue '{queue_name}' -> {uri} ({model})"
        ))
    } else {
        let pk_err = String::from_utf8_lossy(&elevated.stderr);
        Err(format!(
            "Could not add wireless queue: {}",
            if pk_err.trim().is_empty() {
                stderr.trim()
            } else {
                pk_err.trim()
            }
        ))
    }
}

/// Submits a print job to CUPS using `lp`.
pub fn submit_print_job(req: &PrintRequest) -> Result<String, String> {
    if !req.file_path.exists() {
        return Err(format!("File does not exist: {}", req.file_path.display()));
    }

    let mut cmd = Command::new("lp");
    cmd.arg("-d")
        .arg(&req.queue_name)
        .arg("-n")
        .arg(req.copies.max(1).to_string())
        .arg("-o")
        .arg(format!("media={}", req.paper_size))
        .arg("-o")
        .arg(format!("ColorModel={}", req.color_mode))
        .arg("-o")
        .arg(format!("print-quality={}", req.quality));

    if req.fit_to_page {
        cmd.arg("-o").arg("fit-to-page");
    }

    cmd.arg(&req.file_path);

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to invoke lp: {e}"))?;

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(if stdout.is_empty() {
            format!("Print job submitted to {}", req.queue_name)
        } else {
            stdout
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "Print command failed with unknown error".to_string()
        } else {
            stderr
        })
    }
}

pub fn cancel_print_job(job_id: &str) -> Result<String, String> {
    let output = Command::new("cancel")
        .arg(job_id)
        .output()
        .map_err(|e| format!("Failed to run cancel: {e}"))?;
    if output.status.success() {
        Ok(format!("Cancelled job {job_id}"))
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Runs a scan using `scanimage` and saves to the target path.
pub fn run_scan(req: &ScanRequest) -> Result<PathBuf, String> {
    if !req.output_dir.exists() {
        std::fs::create_dir_all(&req.output_dir)
            .map_err(|e| format!("Failed to create output directory: {e}"))?;
    }

    let ext = match req.format.as_str() {
        "jpeg" => "jpg",
        "tiff" => "tiff",
        _ => "png",
    };

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let filename = format!("{}_{}.{}", req.file_stem.trim(), timestamp, ext);
    let out_path = req.output_dir.join(filename);

    let output = Command::new("scanimage")
        .arg("-d")
        .arg(&req.device_id)
        .arg("--resolution")
        .arg(req.resolution.to_string())
        .arg("--mode")
        .arg(&req.mode)
        .arg("--format")
        .arg(&req.format)
        .arg("-o")
        .arg(&out_path)
        .output()
        .map_err(|e| format!("Failed to run scanimage: {e}"))?;

    if output.status.success() && out_path.exists() {
        Ok(out_path)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "scanimage failed without output".to_string()
        } else {
            stderr
        })
    }
}

pub fn launch_scangearmp2() -> Result<String, String> {
    Command::new("scangearmp2")
        .spawn()
        .map(|_| "Launched Canon ScanGear MP2".to_string())
        .map_err(|e| format!("Failed to launch scangearmp2: {e}"))
}

pub fn open_with_system(target: &str) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open {target}: {e}"))
}

/// Generates an inline preview for a selected print file (image, text snippet, or PDF page 1 via pdftoppm).
pub fn prepare_print_preview(path: &Path) -> PrintPreview {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" => {
            PrintPreview::Image(path.to_path_buf())
        }
        "txt" | "md" | "log" | "csv" | "json" | "toml" | "yaml" | "yml" | "rs" => {
            match std::fs::read_to_string(path) {
                Ok(content) => {
                    let mut lines: Vec<&str> = content.lines().take(40).collect();
                    let truncated = content.lines().count() > 40;
                    if truncated {
                        lines.push("… (truncated)");
                    }
                    let mut snippet = lines.join("\n");
                    if snippet.len() > 3000 {
                        snippet.truncate(3000);
                        snippet.push_str("\n… (truncated)");
                    }
                    PrintPreview::Text(snippet)
                }
                Err(e) => PrintPreview::Unsupported(format!("Could not read text preview: {e}")),
            }
        }
        "pdf" => render_pdf_preview(path),
        "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp" => {
            render_office_preview(path)
        }
        _ => PrintPreview::Unsupported(
            "Inline preview is not available for this file type. Click \"Open in Viewer\" to inspect."
                .to_string(),
        ),
    }
}

fn render_pdf_preview(path: &Path) -> PrintPreview {
    let out_base =
        std::env::temp_dir().join(format!("canon-e470-preview-{}", std::process::id()));
    let out_png = out_base.with_extension("png");
    let _ = std::fs::remove_file(&out_png);

    let ok = Command::new("pdftoppm")
        .args(["-png", "-f", "1", "-l", "1", "-singlefile", "-scale-to", "900"])
        .arg(path)
        .arg(&out_base)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if ok && out_png.exists() {
        PrintPreview::Image(out_png)
    } else {
        PrintPreview::Unsupported(
            "PDF inline preview requires `pdftoppm` (poppler). Click \"Open in Viewer\" to inspect."
                .to_string(),
        )
    }
}

fn render_office_preview(path: &Path) -> PrintPreview {
    let soffice = ["libreoffice", "soffice"]
        .into_iter()
        .find(|bin| command_exists(bin));

    let Some(bin) = soffice else {
        return PrintPreview::Unsupported(
            "Office preview (.doc, .docx, .odt, .xlsx, .pptx) requires LibreOffice. Click \"Open in Viewer\" to inspect."
                .to_string(),
        );
    };

    let tmp_dir = std::env::temp_dir().join(format!("canon-e470-office-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preview");
    let tmp_pdf = tmp_dir.join(format!("{stem}.pdf"));
    let _ = std::fs::remove_file(&tmp_pdf);

    let pdf_ok = Command::new(bin)
        .args(["--headless", "--convert-to", "pdf", "--outdir"])
        .arg(&tmp_dir)
        .arg(path)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if pdf_ok && tmp_pdf.exists() {
        if let PrintPreview::Image(png) = render_pdf_preview(&tmp_pdf) {
            return PrintPreview::Image(png);
        }
    }

    // Fallback: ask LibreOffice to convert directly to PNG if pdftoppm is unavailable
    let tmp_png = tmp_dir.join(format!("{stem}.png"));
    let _ = std::fs::remove_file(&tmp_png);
    let png_ok = Command::new(bin)
        .args(["--headless", "--convert-to", "png", "--outdir"])
        .arg(&tmp_dir)
        .arg(path)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if png_ok && tmp_png.exists() {
        PrintPreview::Image(tmp_png)
    } else {
        PrintPreview::Unsupported(
            "Could not render office document preview. Click \"Open in Viewer\" to inspect."
                .to_string(),
        )
    }
}

pub fn default_scans_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let pics = home.join("Pictures").join("PrintStudioScans");
    if Path::new(&home.join("Pictures")).exists() {
        pics
    } else {
        home.join("PrintStudioScans")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_txt_values_from_avahi() {
        let txt = "\"txtvers=1\" \"mpath=http://C7D57E000000.local./canon/ij/command1/port1\" \"adminurl=http://C7D57E000000.local.\"";
        assert_eq!(
            extract_txt_value(txt, "mpath=").as_deref(),
            Some("http://C7D57E000000.local./canon/ij/command1/port1")
        );
        assert_eq!(
            extract_txt_value(txt, "adminurl=").as_deref(),
            Some("http://C7D57E000000.local.")
        );
        assert_eq!(extract_txt_value(txt, "missing="), None);
    }

    #[test]
    fn discovers_local_canon_e470_wirelessly() {
        let snap = discover_all(Some("192.168.1.12"));
        assert!(
            !snap.network_printers.is_empty(),
            "Expected at least one network printer (mDNS or manual IP)"
        );
    }
}
