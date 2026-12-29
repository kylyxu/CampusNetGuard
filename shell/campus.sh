#!/bin/bash

# ==========================================
# 校园网守护 v3.2
# ==========================================

# --- 全局配置 ---
CONFIG_FILE="config.conf"
UA="Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36"

# 颜色定义
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[0;33m'
BLUE='\033[0;34m'
NC='\033[0m'

# --- 核心工具函数 ---

log() {
    # 仅显示秒
    echo -e "[$(date +%T)] $1"
}

ensure_config_key() {
    local key=$1; local default_val=$2
    if ! grep -q "^${key}=" "$CONFIG_FILE"; then echo "${key}=${default_val}" >> "$CONFIG_FILE"; fi
}

init_config() {
    if [ ! -f "$CONFIG_FILE" ]; then touch "$CONFIG_FILE"; fi
    ensure_config_key "USER" ""
    ensure_config_key "PWD" ""
    ensure_config_key "GW_URL" "http://10.224.1.2"
    
    # 默认值初始化为空白
    ensure_config_key "AC_NAME" ""
    ensure_config_key "NAS_IP" ""
    ensure_config_key "SSID" ""
    
    ensure_config_key "SAVED_IP" ""
    # MAC 全 0
    ensure_config_key "SAVED_MAC" "00:00:00:00:00:00"
    
    ensure_config_key "TIMER_INTERVAL" "30"
    ensure_config_key "CHECK_INTERVAL" "5"
    ensure_config_key "TIMEOUT" "3"
    ensure_config_key "TARGET_URL" "http://www.baidu.com"
    
    source "$CONFIG_FILE"
}

# [底层] Python ioctl 获取 IP
fetch_real_ip() {
    local py_script="
import socket, fcntl, struct
try:
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    print(socket.inet_ntoa(fcntl.ioctl(s.fileno(), 0x8915, struct.pack('256s', b'wlan0'))[20:24]))
except: pass
"
    python -c "$py_script" 2>/dev/null
}

# [检测] 网络连通性
check_internet() {
    local http_code=$(curl --interface wlan0 -o /dev/null -s -w "%{http_code}" --connect-timeout ${TIMEOUT:-3} "${TARGET_URL:-http://www.baidu.com}")
    if [ "$http_code" == "200" ] || [ "$http_code" == "302" ]; then return 0; else return 1; fi
}

# --- 核心认证逻辑 ---
do_login() {
    local use_ip=""
    local use_mac="${SAVED_MAC:-00:00:00:00:00:00}"

    if [ -n "$SAVED_IP" ]; then
        use_ip="$SAVED_IP"
    else
        use_ip=$(fetch_real_ip)
        if [ -z "$use_ip" ]; then 
            log "${RED}无法获取IP且未配置锁定IP${NC}"
            return 1
        fi
    fi

    log "发起认证 -> IP:${use_ip} MAC:${use_mac}"
    log "目标服务器: ${GW_URL}"
    
    local qs="wlanuserip=${use_ip}&wlanacname=${AC_NAME}&ssid=${SSID}&nasip=${NAS_IP}&mac=${use_mac}&t=wireless-v2-plain&url=http://www.msftconnecttest.com/redirect"
    local login_url="${GW_URL}/eportal/InterFace.do?method=login"
    
    local response=$(curl --interface wlan0 -s -X POST "$login_url" \
        -H "User-Agent: $UA" -d "userId=${USER}" -d "password=${PWD}" -d "service=internet" \
        --data-urlencode "queryString=${qs}" -d "passwordEncrypt=false")

    if ! command -v jq &> /dev/null; then log "${RED}缺少 jq${NC}"; return 1; fi

    local msg=$(echo "$response" | jq -r '.message')
    local result=$(echo "$response" | jq -r '.result')
    local userIndex=$(echo "$response" | jq -r '.userIndex')

    log "服务器响应: ${msg}"

    if [ "$result" == "success" ] || [[ "$msg" == *"在线"* ]]; then
        if [ -n "$userIndex" ] && [ "$userIndex" != "null" ]; then
            log "获取Token成功，正在切换服务..."
            curl --interface wlan0 -s -X POST "${GW_URL}/eportal/InterFace.do?method=switchService" \
                -H "User-Agent: $UA" -H "Referer: ${GW_URL}/eportal/success.jsp" -H "Origin: ${GW_URL}" \
                -d "userIndex=${userIndex}" -d "serviceName=internet" > /dev/null
            log "服务切换完成 (SwitchService Done)"
        fi
        return 0
    else
        return 1
    fi
}

# --- 功能函数模块 ---

action_lock_ip() {
    log "${YELLOW}读取物理地址...${NC}"
    local current_ip=$(fetch_real_ip)
    if [ -n "$current_ip" ]; then
        SAVED_IP="$current_ip"
        sed -i "s/^SAVED_IP=.*/SAVED_IP=$SAVED_IP/" "$CONFIG_FILE"
        log "${GREEN}IP 已锁定: $SAVED_IP${NC}"
    else
        log "${RED}无法获取 WiFi IP${NC}"
    fi
}

# 纯自动嗅探
action_sniff() {
    log "${YELLOW}访问网关嗅探...${NC}"
    local redirect_url=$(curl --interface wlan0 -Ls -o /dev/null -w %{url_effective} http://1.1.1.1/ --connect-timeout ${TIMEOUT:-5})
    local new_ac=$(echo "$redirect_url" | grep -oP 'wlanacname=\K[^&]+')
    local new_nas=$(echo "$redirect_url" | grep -oP 'nasip=\K[^&]+')
    
    if [ -n "$new_ac" ]; then
        AC_NAME="$new_ac"; [ -n "$new_nas" ] && NAS_IP="$new_nas"
        sed -i "s/^AC_NAME=.*/AC_NAME=$AC_NAME/" "$CONFIG_FILE"
        sed -i "s/^NAS_IP=.*/NAS_IP=$NAS_IP/" "$CONFIG_FILE"
        log "${GREEN}更新成功: $AC_NAME${NC}"
    else
        log "${RED}嗅探失败${NC}"
    fi
}

mode_monitor() {
    clear
    echo "=== 网址检测 (按 q 键返回) ==="
    echo "检测间隔: ${CHECK_INTERVAL}s | 超时: ${TIMEOUT}s"
    echo "----------------------------"
    
    while true; do
        if check_internet; then
            echo -ne "\r[$(date +%T)] ${GREEN}网络正常${NC}   "
        else
            echo -e "\n[$(date +%T)] ${RED}断网，发起重连...${NC}"
            do_login
        fi
        
        read -t ${CHECK_INTERVAL:-5} -n 1 -s key
        if [[ $key == "q" ]]; then break; fi
    done
}

# 原神启动！！！(获取IP + 网址检测)
mode_genshin() {
    echo -e "${YELLOW}=== 原神启动！！！ ===${NC}"
    # 1. 先执行获取IP
    action_lock_ip
    # 2. 只有获取到IP才继续
    if [ -z "$SAVED_IP" ]; then
        log "${RED}启动失败: 未能获取IP${NC}"
        read -p "按回车返回..."
        return
    fi
    
    echo "----------------------------"
    # 2. 第二步：立刻发起一次主动认证 (不管现在有没有网)
    log "${YELLOW}正在发起启动认证...${NC}"
    do_login
    
    echo "----------------------------"
    echo "IP锁定认证完成，进入检测模式..."
    sleep 1
    # 3. 进入监测模式
    mode_monitor
}

mode_timer() {
    clear
    echo "=== 定时保活模式 (按 q 键返回) ==="
    echo "发送间隔: ${TIMER_INTERVAL}s"
    echo "----------------------------"
    while true; do
        do_login
        echo -ne "\r[$(date +%T)] 等待 ${TIMER_INTERVAL} 秒..."
        read -t ${TIMER_INTERVAL:-30} -n 1 -s key
        if [[ $key == "q" ]]; then break; fi
        echo ""
    done
}

action_manual_reconnect() {
    echo "----------------------------"
    do_login
    echo "----------------------------"
    read -p "按回车返回..."
}

# 系统设置 (包含高级网络参数)
menu_sys_settings() {
    while true; do
        clear
        echo "=== 系统参数设置 ==="
        echo "1. 账号: $USER"
        echo "2. 密码: $PWD"
        echo "3. 网关: $GW_URL"
        echo "4. MAC地址: $SAVED_MAC"
        echo "--------------------"
        echo "5. 检测频率: $CHECK_INTERVAL"
        echo "6. 定时间隔: $TIMER_INTERVAL"
        echo "7. 超时时间: $TIMEOUT"
        echo "8. 目标网址: $TARGET_URL"
        echo "--------------------"
        # [修改] 这里不再有默认文字，直接显示变量，如果为空就显示空白
        echo "9. AC Name: $AC_NAME"
        echo "10. NAS IP: $NAS_IP"
        echo "11. SSID: $SSID"
        echo "--------------------"
        echo "12. 返回"
        echo "--------------------"
        read -p "修改项目 [1-12]: " sopt
        
        case $sopt in
            1) read -p "输入账号: " v; USER=$v; sed -i "s/^USER=.*/USER=$USER/" "$CONFIG_FILE" ;;
            2) read -p "输入密码: " v; PWD=$v; sed -i "s/^PWD=.*/PWD=$PWD/" "$CONFIG_FILE" ;;
            3) read -p "输入网关: " v; GW_URL=$v; sed -i "s|^\(GW_URL=\).*|\1$GW_URL|" "$CONFIG_FILE" ;;
            4) read -p "输入MAC: " v; SAVED_MAC=$v; sed -i "s/^SAVED_MAC=.*/SAVED_MAC=$SAVED_MAC/" "$CONFIG_FILE" ;;
            5) read -p "输入频率: " v; CHECK_INTERVAL=$v; sed -i "s/^CHECK_INTERVAL=.*/CHECK_INTERVAL=$CHECK_INTERVAL/" "$CONFIG_FILE" ;;
            6) read -p "输入间隔: " v; TIMER_INTERVAL=$v; sed -i "s/^TIMER_INTERVAL=.*/TIMER_INTERVAL=$TIMER_INTERVAL/" "$CONFIG_FILE" ;;
            7) read -p "输入超时: " v; TIMEOUT=$v; sed -i "s/^TIMEOUT=.*/TIMEOUT=$TIMEOUT/" "$CONFIG_FILE" ;;
            8) read -p "网址: " v; TARGET_URL=$v; sed -i "s|^TARGET_URL=.*|TARGET_URL=$TARGET_URL|" "$CONFIG_FILE" ;;
            
            # 回车填入默认值逻辑保持不变
            9) 
                read -p "输入 AC Name (回车默认 TSXY-HX-18007): " v
                AC_NAME=${v:-TSXY-HX-18007}
                sed -i "s/^AC_NAME=.*/AC_NAME=$AC_NAME/" "$CONFIG_FILE" 
                ;;
            10) 
                read -p "输入 NAS IP (回车默认 10.191.0.1): " v
                NAS_IP=${v:-10.191.0.1}
                sed -i "s/^NAS_IP=.*/NAS_IP=$NAS_IP/" "$CONFIG_FILE" 
                ;;
            11) read -p "输入 SSID: " v; SSID=$v; sed -i "s/^SSID=.*/SSID=$SSID/" "$CONFIG_FILE" ;;
            
            12) return ;;
        esac
    done
}

# --- 主菜单 ---
init_config
while true; do
    clear
    echo "=== 校园网守护 ==="
    echo "IP: ${SAVED_IP:-未锁定} | MAC: ${SAVED_MAC}"
    echo "认证服务器: $GW_URL"
    echo "----------------------------"
    echo "1. 原神启动！！！"
    echo "2. 网址检测"
    echo "3. 定时保活"
    echo "4. 手动触发重连"
    echo "5. 获取并锁定本机IP"
    echo "6. 自动嗅探参数"
    echo "7. 系统设置"
    echo "8. 退出"
    echo "----------------------------"
    read -p "请选择: " c
    case $c in
        1) [ -z "$USER" ] && echo "设置账号!" && sleep 1 || mode_genshin ;;
        2) [ -z "$USER" ] && echo "设置账号!" && sleep 1 || mode_monitor ;;
        3) [ -z "$USER" ] && echo "设置账号!" && sleep 1 || mode_timer ;;
        4) [ -z "$USER" ] && echo "设置账号!" || action_manual_reconnect ;;
        5) action_lock_ip; read -p "按回车继续..." ;;
        6) action_sniff; read -p "按回车继续..." ;; 
        7) menu_sys_settings ;;
        8) exit 0 ;;
    esac
done
