cd /tmp/f/net; (python3 raw.py 18300 >/dev/null 2>raw.err </dev/null & echo $! > raw.pid); sleep 0.5
env -u http_proxy -u https_proxy -u HTTP_PROXY -u HTTPS_PROXY -u ALL_PROXY -u all_proxy timeout 80 /tmp/lute1/x/lute client2.luau > CC.txt 2>cc.err; kill $(cat raw.pid)
n(){ sed -E 's/after [0-9]+ ms/after N ms/;s/client2/client/;s/0x[0-9a-f]+$/P/' $1; }; diff <(n CL.txt) <(n CC.txt) | cut -c1-300 | head -${1:-60}; head -c 300 cc.err
