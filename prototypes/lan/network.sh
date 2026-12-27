#!/bin/bash
# Два «компьютера» в одной сети на одном Linux: sudo network.sh <программа> <серия> [настройки netem]
# Например: network.sh lan episode.mkv delay 15ms 10ms loss 1% rate 25mbit
set -e
lan=$1 file=$2; shift 2
# Имена свои у каждого запуска: проверки можно гонять разом.
a=lan-a-$$ b=lan-b-$$
clean() { kill $host 2>/dev/null || true; for n in $a $b; do ip netns del $n 2>/dev/null || true; done; }
trap clean EXIT; clean
ip netns add $a; ip netns add $b
ip link add lan0 netns $a type veth peer name lan0 netns $b
for n in $a $b; do
  ip -n $n link set lo up; ip -n $n link set lan0 up
  ip -n $n addr add 10.77.0.$([ $n = $a ] && echo 1 || echo 2)/24 brd + dev lan0
  # Пакеты обычного размера и очередь 300, как у роутера: иначе в очереди застревают десятки мегабайт.
  ip -n $n link set lan0 gso_max_segs 1
  [ $# = 0 ] || ip netns exec $n tc qdisc add dev lan0 root netem limit 300 "$@"
done
if [ -n "$NO_BROADCAST" ]; then
  ip netns exec $a iptables -A INPUT -i lan0 -m addrtype --dst-type BROADCAST -j DROP
fi
log=$(mktemp); chmod 644 $log
ip netns exec $a "$lan" host "$file" --own 10.77.0.1 --code ABC234 --hidden > $log 2>&1 &
host=$!
sleep 2
if [ -n "$BREAK" ]; then
  (sleep $BREAK; ip -n $b link set lan0 down; echo '— связь пропала'; sleep ${BREAK_FOR:-8}; ip -n $b link set lan0 up; echo '— связь вернулась') &
fi
ip netns exec $b "$lan" guest ${CODE:-abc-234} --own 10.77.0.2 --check ${SECONDS_TO_WATCH:-15} --cache ${CACHE:-64} | tee $log.guest | grep --line-buffered -v -E "^(T|${HIDE:-Лобби})" || true
# На сколько секунд расходятся двое: место каждого приводим к одному моменту.
python3 - $log $log.guest <<'P'
import sys
def read(p): return [tuple(map(float,l.split()[1:])) for l in open(p) if l.startswith('T ')]
a,b=map(read,sys.argv[1:])
gaps=[]
for now,place in b:
    near=min(a,key=lambda x:abs(x[0]-now),default=None)
    if near and abs(near[0]-now)<1.1: gaps.append(place-near[1]-(now-near[0]))
if gaps: print("Расхождение, с: худшее %.3f, обычное %.3f"%(max(map(abs,gaps)),sorted(map(abs,gaps))[len(gaps)//2]))
P
