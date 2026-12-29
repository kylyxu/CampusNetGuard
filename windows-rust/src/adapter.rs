use std::ffi::c_void;
use std::mem::size_of;
use std::net::{Ipv4Addr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::process::Command;
use std::ptr;
use std::sync::OnceLock;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::NetworkManagement::WiFi::{
    wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
};
use windows_sys::Win32::System::Rpc::{UuidCreateSequential, RPC_S_UUID_NO_ADDRESS};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

// 与 Python main.py 的 get_local_ip 一致：
// re.search(r"//([^:/]+)", target_ip) 取主机，取不到则用 8.8.8.8。
pub fn local_ip(target: &str) -> Result<String, String> {
    let host = extract_host(target).unwrap_or_else(|| "8.8.8.8".to_string());
    let addrs = (host.as_str(), 80u16)
        .to_socket_addrs()
        .map_err(|e| format!("IP获取失败: {e}"))?
        .collect::<Vec<_>>();
    let addr = addrs
        .into_iter()
        .find(|a| a.is_ipv4())
        .ok_or_else(|| format!("IP获取失败: 无法解析 {host}"))?;
    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
        .map_err(|e| format!("IP获取失败: {e}"))?;
    socket
        .connect(addr)
        .map_err(|e| format!("IP获取失败: {e}"))?;
    match socket.local_addr() {
        Ok(std::net::SocketAddr::V4(v4)) => Ok(v4.ip().to_string()),
        Ok(_) => Err("IP获取失败: 非 IPv4 地址".into()),
        Err(e) => Err(format!("IP获取失败: {e}")),
    }
}

fn extract_host(target: &str) -> Option<String> {
    let start = target.find("//")? + 2;
    let rest = &target[start..];
    let end = rest.find([':', '/']).unwrap_or(rest.len());
    if end == 0 {
        None
    } else {
        Some(rest[..end].to_string())
    }
}

// 与 Python uuid.getnode() 在 Windows 上走 _uuid.UuidCreateSequential 一致，取末 6 字节。
pub fn local_mac() -> Result<String, String> {
    static CACHED: OnceLock<String> = OnceLock::new();
    if let Some(mac) = CACHED.get() {
        return Ok(mac.clone());
    }
    let mut guid: GUID = unsafe { std::mem::zeroed() };
    let status = unsafe { UuidCreateSequential(&mut guid) };
    if status != 0 && status != RPC_S_UUID_NO_ADDRESS {
        return Err(format!("MAC获取失败: UuidCreateSequential {status}"));
    }
    let mut bytes = [0u8; 16];
    bytes[0..4].copy_from_slice(&guid.data1.to_le_bytes());
    bytes[4..6].copy_from_slice(&guid.data2.to_le_bytes());
    bytes[6..8].copy_from_slice(&guid.data3.to_le_bytes());
    bytes[8..16].copy_from_slice(&guid.data4);
    let mac = format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    );
    let _ = CACHED.set(mac.clone());
    Ok(mac)
}

// 与 Python 一致：netsh wlan show interfaces，GBK 解码，匹配第一个 SSID 行。
pub fn current_ssid() -> Option<String> {
    if let Some(found) = netsh_ssid() {
        if let Some(ssid) = found {
            return Some(ssid);
        }
        return None;
    }
    current_ssid_wlan_api()
}

fn netsh_ssid() -> Option<Option<String>> {
    use std::os::windows::process::CommandExt;
    let output = Command::new("cmd")
        .args(["/C", "netsh wlan show interfaces"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = gbk_ignore(&output.stdout);
    for line in text.lines() {
        if let Some(pos) = line.find("SSID") {
            let after = &line[pos + 4..];
            let trimmed =
                after.trim_start_matches(|c: char| c.is_whitespace() && c != '\n' && c != '\r');
            if let Some(rest) = trimmed.strip_prefix(':') {
                let rest =
                    rest.trim_start_matches(|c: char| c.is_whitespace() && c != '\n' && c != '\r');
                let value = rest.lines().next().unwrap_or("").trim().to_string();
                return Some(if value.is_empty() { None } else { Some(value) });
            }
        }
    }
    Some(None)
}

pub fn gbk_strict(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};
    if bytes.is_empty() {
        return Some(String::new());
    }
    unsafe {
        let mut buf = vec![0u16; bytes.len() + 1];
        let n = MultiByteToWideChar(
            936,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            bytes.len() as i32,
            buf.as_mut_ptr(),
            buf.len() as i32,
        );
        if n <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

fn gbk_ignore(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            out.push(b as char);
            i += 1;
            continue;
        }
        let width = if (0x81..=0xfe).contains(&b) { 2 } else { 1 };
        if width == 2 && i + 1 < bytes.len() {
            if let Some(s) = gbk_strict(&bytes[i..i + 2]) {
                out.push_str(&s);
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    out
}
fn current_ssid_wlan_api() -> Option<String> {
    unsafe {
        let mut handle: HANDLE = ptr::null_mut();
        let mut negotiated_version = 0u32;
        if WlanOpenHandle(2, ptr::null(), &mut negotiated_version, &mut handle) != ERROR_SUCCESS
            || handle.is_null()
        {
            return None;
        }
        let result = ssid_from_handle(handle);
        WlanCloseHandle(handle, ptr::null());
        result
    }
}

unsafe fn ssid_from_handle(handle: HANDLE) -> Option<String> {
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
    if WlanEnumInterfaces(handle, ptr::null(), &mut list) != ERROR_SUCCESS || list.is_null() {
        return None;
    }
    let count = (*list).dwNumberOfItems.min(64) as usize;
    let interfaces = (*list).InterfaceInfo.as_ptr();
    for index in 0..count {
        let info = &*interfaces.add(index);
        if info.isState != wlan_interface_state_connected {
            continue;
        }
        let mut data_size = 0u32;
        let mut data: *mut c_void = ptr::null_mut();
        let mut value_type = 0;
        let rc = WlanQueryInterface(
            handle,
            &info.InterfaceGuid,
            wlan_intf_opcode_current_connection,
            ptr::null(),
            &mut data_size,
            &mut data,
            &mut value_type,
        );
        if data.is_null() {
            continue;
        }
        let ssid = if rc == ERROR_SUCCESS
            && data_size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>()
        {
            let attributes = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            let dot11 = &attributes.wlanAssociationAttributes.dot11Ssid;
            let length = (dot11.uSSIDLength as usize).min(dot11.ucSSID.len());
            let s = String::from_utf8_lossy(&dot11.ucSSID[..length])
                .trim()
                .to_string();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        } else {
            None
        };
        WlanFreeMemory(data);
        if ssid.is_some() {
            WlanFreeMemory(list as *mut c_void);
            return ssid;
        }
    }
    WlanFreeMemory(list as *mut c_void);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_matches_python_regex() {
        assert_eq!(
            extract_host("http://10.224.1.2").as_deref(),
            Some("10.224.1.2")
        );
        assert_eq!(
            extract_host("http://gw.example:8080/eportal").as_deref(),
            Some("gw.example")
        );
        assert_eq!(extract_host("10.224.1.2"), None);
    }

    #[test]
    fn mac_matches_python_uuid_getnode() {
        let py = std::process::Command::new("python")
            .args(["-c", "import uuid; print('%012x' % uuid.getnode())"])
            .output()
            .expect("python");
        assert!(py.status.success());
        let expected = String::from_utf8(py.stdout).unwrap().trim().to_string();
        assert_eq!(local_mac().unwrap(), expected);
    }
}
