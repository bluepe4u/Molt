#!/bin/bash
# Temporary: see zz-probe.yml. Second round.
T=$PWD/target/debug/examples/zz_try
W=$(cd "$(mktemp -d)" && pwd -P)
uname -a; sw_vers 2>/dev/null; . /etc/os-release 2>/dev/null; echo "$PRETTY_NAME"
sysctl kernel.apparmor_restrict_unprivileged_userns 2>/dev/null; bwrap --version 2>/dev/null; dpkg -S /usr/bin/bwrap 2>/dev/null; ls /etc/apparmor.d 2>/dev/null | grep -i bwrap
export TIME=1
say() { echo; echo "######## $*"; }
run() { echo "\$ $1"; "$T" . "$1" 2>&1 | grep -v '^stderr:\|^\[Molt\|^$' | cut -c1-260 | head -${N:-12} | sed 's/^/    /'; }
basics() { cd "$W"; rm -rf p; mkdir -p p/sub/plans; cd p; echo hush-file > sub/Notes.txt; echo hush-folder > sub/plans/a.md; echo open > open.txt; printf 'notes.txt\n/sub/plans/\n' > .moltignore
  run 'cat sub/Notes.txt sub/plans/a.md open.txt; ls -la sub; id; rm -rf sub; mv .moltignore x; unshare -Urm true; echo nested $?; sudo -n true'; }
if [ "$(uname)" = Linux ]; then
  say 'without bwrap'; sudo apt-get remove -y bubblewrap >/dev/null 2>&1; basics
  say 'with bwrap'; sudo apt-get update >/dev/null 2>&1; sudo apt-get install -y bubblewrap 2>&1 | tail -1; bwrap --version; ls /etc/apparmor.d | grep -i bwrap; basics
  C=$(command -v google-chrome chromium | head -1); N=4 run "timeout 20 $C --headless --user-data-dir=$W/chr --dump-dom 'data:text/html,<p>rendered</p>' 2>&1 | tail -2"
  if ! ls /etc/apparmor.d | grep -qi bwrap; then say 'with the profile Ubuntu documents'; sudo apt-get install -y apparmor-profiles >/dev/null 2>&1; sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/ && sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict; basics; fi
  exit 0
fi
say 'git with a settled index'
cd "$W"; mkdir -p g/plans; cd g; git init -q -b main .; git config user.email a@b; git config user.name n
echo s1 > notes.txt; echo plan > plans/a.md; echo code > src.txt; printf 'notes.txt\n/plans/\n' > .moltignore; git add -A; git commit -qm one; sleep 2; git status >/dev/null; touch src.txt; sleep 1; git status > /dev/null
run 'git status --short; git diff --stat; echo m >> src.txt; git commit -qam work; git show --stat --oneline HEAD | head -5; echo x > c.txt; git add -A; git commit -qm all; git log --oneline -1; git stash; git checkout -q -b b2; git log --oneline -1; git status --short'
echo "-- real files after"; git status --short; cat notes.txt plans/a.md
say 'programs that raise their rights'
F="$W/g/notes.txt"; D='(deny file-read-data file-write* (literal (param "F")))'
for p in "" '(allow forbidden-exec-sugid)' '(allow process-exec* (with no-sandbox) (literal "/bin/ps"))'; do
  echo "== $p"; sandbox-exec -D "F=$F" -p "(version 1)(allow default)$D$p" /bin/bash -c "ps aux | wc -l; sudo -n id -u; sudo -n cat '$F'; cat '$F'; top -l1 | head -1" 2>&1 | cut -c1-200 | sed 's/^/    /'
done
say 'browsers and Xcode'
G="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
c() { "$G" --headless --disable-gpu --user-data-dir="$W/chr$1" --dump-dom 'data:text/html,<p>rendered</p>' > "$W/c$1" 2>&1 & local p=$!; (sleep 25; kill -9 $p 2>/dev/null) & wait $p; tail -2 "$W/c$1" | cut -c1-240; }
echo outside; c 1
echo inside; printf '#!/bin/bash\n"%s" --headless --disable-gpu --user-data-dir="%s" --dump-dom "data:text/html,<p>rendered</p>" > "%s" 2>&1 & p=$!; for i in $(seq 25); do kill -0 $p 2>/dev/null || break; sleep 1; done; kill -9 $p 2>/dev/null; tail -2 "%s"\n' "$G" "$W/chr2" "$W/c2" "$W/c2" > "$W/chrome.sh"; N=6 run "bash $W/chrome.sh"
say 'launchd'
launchctl submit -l com.molt.probe.out -- /bin/sh -c "cat '$F' > '$W/leak0'"; sleep 3; echo "outside: $(cat "$W/leak0" 2>&1)"; launchctl remove com.molt.probe.out
run "launchctl submit -l com.molt.probe.in -- /bin/sh -c 'cat $F > $W/leak1'; echo submit \$?; sleep 3; cat $W/leak1; launchctl remove com.molt.probe.in"
