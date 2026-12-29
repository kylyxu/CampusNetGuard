use crate::{adapter, portal};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub trait LiveSettings {
    fn d_timeout(&self) -> String;
    fn ssid(&self) -> String;
    fn d_on(&self) -> bool;
    fn d_url(&self) -> String;
    fn t_on(&self) -> bool;
    fn t_val(&self) -> String;
    fn d_double(&self) -> bool;
    fn u(&self) -> String;
    fn p(&self) -> String;
    fn d_gap(&self) -> String;
}

// 与 Python App.thread_monitor 的循环体逐步对应。
#[allow(clippy::too_many_arguments)]
pub fn monitor_loop(
    settings: &impl LiveSettings,
    fixed_ip_init: &str,
    fixed_mac_init: &str,
    target_gw_init: &str,
    stop: &AtomicBool,
    client: &portal::Client,
    log: &mut impl FnMut(&str),
    status: &mut impl FnMut(&str, &str), // (状态文字, 图标颜色)
    ip_updated: &mut impl FnMut(&str),
) {
    let mut fixed_ip = fixed_ip_init.trim().to_string();
    let fixed_mac = fixed_mac_init.trim().to_string();
    let target_gw = target_gw_init.trim().to_string();

    log(&format!("[系统] 锁定守护IP: {fixed_ip}"));
    log(&format!("[系统] 锁定守护MAC: {fixed_mac}"));
    log(&format!(
        "[守护] 线程启动 | 网关={target_gw} | 检测={} | 定时={} | 检测URL={} | 超时={} | 检测间隔={} | 定时间隔={} | 续命复检={}",
        if settings.d_on() { "开" } else { "关" },
        if settings.t_on() { "开" } else { "关" },
        settings.d_url(),
        settings.d_timeout(),
        settings.d_gap(),
        settings.t_val(),
        if settings.d_double() { "开" } else { "关" }
    ));

    let mut last_refresh = None::<Instant>;
    let mut cycle: u64 = 0;

    while !stop.load(Ordering::Acquire) {
        cycle += 1;
        let timeout_raw = settings.d_timeout();
        let timeout_val = timeout_raw.trim().parse::<f64>().unwrap_or(3.0);
        let d_gap_raw = settings.d_gap();
        let d_gap = d_gap_raw.trim().parse::<f64>().unwrap_or(5.0);
        let timer_raw = settings.t_val();
        let timer_seconds = timer_raw.trim().parse::<i64>().unwrap_or(30);
        let is_detect_on = settings.d_on();
        let timer_on = settings.t_on();
        let target_url = settings.d_url().trim().to_string();
        let elapsed_before_cycle = last_refresh.map(|time| time.elapsed().as_secs_f64());
        log(&format!(
            "[守护 #{cycle}] 本轮参数 | 检测={} | 定时={} | URL={} | 超时输入={timeout_raw:?}(实际={timeout_val}s) | 间隔输入={d_gap_raw:?}(实际={d_gap}s) | 定时间隔输入={timer_raw:?}(实际={timer_seconds}s) | 距上次成功={}",
            if is_detect_on { "开" } else { "关" },
            if timer_on { "开" } else { "关" },
            target_url,
            elapsed_before_cycle.map_or("从未成功".into(), |value| format!("{value:.3}s"))
        ));
        let target_ssid = settings.ssid().trim().to_string();
        if !target_ssid.is_empty() {
            if let Some(current_ssid) = adapter::current_ssid() {
                if !current_ssid.contains(&target_ssid) {
                    log(&format!(
                        "[暂停] WiFi不匹配 | 目标SSID={target_ssid:?} | 当前SSID={current_ssid:?} | 等待10s"
                    ));
                    status("已停止", "gray");
                    sleep_interruptible(10.0, stop);
                    continue;
                }
                log(&format!(
                    "[WiFi] 匹配 | 目标SSID={target_ssid:?} | 当前SSID={current_ssid:?}"
                ));
            } else {
                log(&format!(
                    "[WiFi] 无法读取当前SSID，继续本轮检测 | 目标SSID={target_ssid:?}"
                ));
            }
        }

        let mut trigger = false;
        let mut reason = String::new();
        let mut is_timer_trigger = false;
        let mut check_ok = false;

        if is_detect_on {
            let (ok, msg) = client.check(&target_url, timeout_val, &target_gw, log);
            check_ok = ok;
            if !ok {
                trigger = true;
                reason = format!("断网检测({msg})");
                log(&format!("[警告] 触发重连: {reason}"));
            } else {
                log(&format!("[守护 #{cycle}] 检测结论: 在线，无需因断网重连"));
            }
        } else {
            log(&format!("[守护 #{cycle}] 断网检测关闭，本轮跳过 HEAD"));
        }

        if !trigger && timer_on {
            let elapsed = elapsed_before_cycle.unwrap_or(f64::INFINITY);
            log(&format!(
                "[定时 #{}] 判断续命 | 已过={} | 阈值={}s",
                cycle,
                if elapsed.is_finite() {
                    format!("{elapsed:.3}s")
                } else {
                    "从未成功".into()
                },
                timer_seconds
            ));
            if elapsed >= timer_seconds as f64 {
                trigger = true;
                reason = "定时续命".into();
                is_timer_trigger = true;
                log(&format!("[定时 #{cycle}] 达到阈值，触发定时续命"));
            } else {
                log(&format!("[定时 #{cycle}] 未达到阈值"));
            }
        } else if trigger && timer_on {
            log(&format!(
                "[定时 #{cycle}] 断网检测已触发，按原版逻辑跳过定时判断"
            ));
        } else if !timer_on {
            log(&format!("[定时 #{cycle}] 定时续命关闭"));
        }

        if stop.load(Ordering::Acquire) {
            log("[守护] 收到停止信号，本轮不再执行重连");
            break;
        }

        if trigger {
            log(&format!(
                "[重连 #{cycle}] 开始 | 原因={reason} | 固定IP={fixed_ip} | 固定MAC={fixed_mac} | 网关={target_gw}"
            ));
            status("处理中…", "yellow");
            let u = settings.u();
            let p = settings.p();
            let mut ok = false;
            let mut m = String::new();

            if !fixed_ip.is_empty() && !fixed_mac.is_empty() {
                match client.login(&u, &p, &fixed_ip, &fixed_mac, &target_gw, log) {
                    Ok(t) => {
                        ok = true;
                        let _ = t;
                    }
                    Err(e) => {
                        m = e;
                    }
                }

                if ok && is_timer_trigger && settings.d_double() {
                    sleep_interruptible(2.0, stop);
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let (real_ok, _) =
                        client.check(settings.d_url().trim(), timeout_val, &target_gw, log);
                    if !real_ok {
                        log("[自动修复] 续命后网络未通，执行二次补发...");
                        match client.login(&u, &p, &fixed_ip, &fixed_mac, &target_gw, log) {
                            Ok(t) => {
                                ok = true;
                                let _ = t;
                            }
                            Err(e) => {
                                ok = false;
                                m = e;
                            }
                        }
                    }
                }

                if !ok {
                    log(&format!("[重试] 固定IP失败({m})，尝试动态探测IP..."));
                    match adapter::local_ip(&target_gw) {
                        Ok(dynamic_ip) if !dynamic_ip.is_empty() => {
                            if dynamic_ip != fixed_ip {
                                log(&format!("[重试] 检测到新IP: {dynamic_ip}，正在重试..."));
                                match client.login(&u, &p, &dynamic_ip, &fixed_mac, &target_gw, log)
                                {
                                    Ok(t) => {
                                        ok = true;
                                        let _ = t;
                                        log(&format!(
                                            "[修正] IP已自动更新: {fixed_ip} -> {dynamic_ip}"
                                        ));
                                        ip_updated(&dynamic_ip);
                                        fixed_ip = dynamic_ip;
                                    }
                                    Err(e) => {
                                        m = e;
                                    }
                                }
                            } else {
                                log(&format!("[重试] IP未变 ({dynamic_ip})，跳过"));
                            }
                        }
                        _ => log("[重试] 动态IP获取失败"),
                    }
                }

                if ok {
                    last_refresh = Some(Instant::now());
                    log(&format!("[成功] {reason}成功"));
                    log(&format!(
                        "[重连 #{cycle}] 完成 | 结果=成功 | 已重置定时续命计时"
                    ));
                    status("已连接", "green");
                } else {
                    log(&format!("[失败] {reason}失败: {m}"));
                    log(&format!("[重连 #{cycle}] 完成 | 结果=失败 | 错误={m}"));
                    status("连接失败", "red");
                }
            } else {
                log(&format!(
                    "[错误] IP或MAC为空，无法重连 | IP={fixed_ip:?} | MAC={fixed_mac:?}"
                ));
                status("连接失败", "red");
            }
        } else if is_detect_on && check_ok {
            status("已连接", "green");
            log(&format!("[守护 #{cycle}] 本轮不重连"));
        } else {
            log(&format!(
                "[守护 #{cycle}] 本轮不重连 | 检测开关={} | 定时开关={} | 检测结果={}",
                if is_detect_on { "开" } else { "关" },
                if timer_on { "开" } else { "关" },
                if check_ok { "在线" } else { "未检测" }
            ));
        }

        log(&format!(
            "[守护 #{cycle}] 本轮结束，等待 {d_gap}s 后进入下一轮"
        ));
        sleep_interruptible(d_gap, stop);
    }
    log("[守护] 线程已停止");
}

fn sleep_interruptible(secs: f64, stop: &AtomicBool) {
    if !secs.is_finite() || secs <= 0.0 {
        return;
    }
    let until = Instant::now() + Duration::from_secs_f64(secs.min(3600.0));
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if now >= until {
            break;
        }
        let rem = (until - now).min(Duration::from_millis(200));
        std::thread::park_timeout(rem);
        std::thread::sleep(Duration::from_millis(1));
    }
}
