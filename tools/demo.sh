#!/usr/bin/env bash
set -euo pipefail

version=26.4.1
server_port=25599
dashboard_port=3300
java_major=25
root="${MC_STRESS_DIR:-$PWD}"
demo="${MC_STRESS_DEMO_DIR:-$HOME/mc-stress-demo}"
jar="paper-$version.jar"
tool="$root/target/release/mc-stress"

fail() {
    echo "$1" >&2
    exit 1
}

running() {
    [ -f "$demo/$1.pid" ] && grep -qa -- "$2" "/proc/$(cat "$demo/$1.pid")/cmdline" 2>/dev/null
}

stop_one() {
    if running "$1" "$2"; then
        local pid
        pid="$(cat "$demo/$1.pid")"
        kill "$pid"
        while kill -0 "$pid" 2>/dev/null; do sleep 1; done
    fi
    rm -f "$demo/$1.pid"
}

if [ "${1:-}" = stop ]; then
    stop_one tool mc-stress
    stop_one server "$jar"
    echo "Demo fermata."
    exit 0
fi

[ -x "$tool" ] || fail "Manca $tool: lancia prima cargo build --release in $root."
java -version 2>&1 | grep -Eq "version \"($java_major|2[6-9]|[3-9][0-9])" || fail "Serve Java $java_major o superiore."
if running server "$jar" || running tool mc-stress; then
    fail "La demo è già attiva: fermala con l'argomento stop."
fi
for port in "$server_port" "$dashboard_port"; do
    if (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
        fail "La porta $port è già occupata."
    fi
done

mkdir -p "$demo"
cd "$demo"

if ! grep -qs '^eula=true' eula.txt; then
    read -r -p "Accetti l'EULA di Minecraft (https://aka.ms/MinecraftEULA)? (s/n) " answer
    [ "$answer" = s ] || fail "EULA non accettata."
    echo 'eula=true' > eula.txt
fi

if [ ! -f "$jar" ]; then
    echo "Scarico Paper $version..."
    build="$(curl -fsSL -A mc-stress-demo "https://fill.papermc.io/v3/projects/paper/versions/$version/builds/latest")"
    read -r url sha < <(printf '%s' "$build" | python3 -I -c 'import json, sys; d = json.load(sys.stdin)["downloads"]["server:default"]; print(d["url"], d["checksums"]["sha256"])')
    curl -fsSL -A mc-stress-demo -o "$jar.part" "$url"
    echo "$sha  $jar.part" | sha256sum -c --quiet || fail "Download di Paper corrotto: riprova."
    mv "$jar.part" "$jar"
fi

[ -f server.properties ] || printf '%s\n' server-ip=127.0.0.1 "server-port=$server_port" online-mode=false white-list=false enforce-whitelist=false view-distance=6 simulation-distance=5 spawn-protection=0 max-players=500 motd=MC-Stress-demo > server.properties
[ -f bukkit.yml ] || [ -f config/paper-global.yml ] || printf 'settings:\n  connection-throttle: -1\n' > bukkit.yml
if [ ! -f ops.json ]; then
    hex="$(printf 'OfflinePlayer:Bot_1' | md5sum)"
    variant="$(printf '%x' $(((16#${hex:16:1} & 3) | 8)))"
    uuid="${hex:0:8}-${hex:8:4}-3${hex:13:3}-$variant${hex:17:3}-${hex:20:12}"
    printf '[{"uuid":"%s","name":"Bot_1","level":4,"bypassesPlayerLimit":false}]\n' "$uuid" > ops.json
fi

echo "Avvio il server di prova (il primo avvio richiede qualche minuto)..."
rm -f logs/latest.log
setsid nohup java -Xms2G -Xmx2G -jar "$jar" nogui > console.log 2>&1 < /dev/null &
echo $! > server.pid
until grep -qs 'Done (' logs/latest.log; do
    running server "$jar" || fail "Il server si è chiuso: controlla $demo/console.log."
    sleep 2
done

PORT="$dashboard_port" NO_BROWSER=1 setsid nohup "$tool" > tool.log 2>&1 < /dev/null &
echo $! > tool.pid
until grep -qs 'key=' tool.log; do
    running tool mc-stress || fail "MC-Stress non è partito: controlla $demo/tool.log."
    sleep 1
done

grep 'key=' tool.log
echo
echo "Apri sul telefono il link 'Phone / PC'."
echo "PRIMA di premere Start metti Port $server_port: 25565 potrebbe essere il tuo server vero."
echo "Per fermare tutto rilancia lo script con l'argomento stop."
