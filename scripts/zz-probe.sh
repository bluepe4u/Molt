#!/bin/bash
# Temporary: see zz-probe.yml.
T=$PWD/target/debug/examples/zz_try
W=$(cd "$(mktemp -d)" && pwd -P)
uname -a; sw_vers 2>/dev/null; id -un
sysctl kernel.apparmor_restrict_unprivileged_userns 2>/dev/null
export TIME=1
say() { echo; echo "######## $*"; }
run() { echo "\$ $1"; "$T" . "$1" 2>&1 | grep -v '^stderr:\|^\[Molt\|^$' | cut -c1-240 | head -${N:-12} | sed 's/^/    /'; }
fresh() { cd "$W"; rm -rf p; mkdir -p p/sub/plans; cd p; echo hush-file > sub/Notes.txt; echo hush-folder > sub/plans/a.md; echo open > open.txt; printf 'notes.txt\n/sub/plans/\n' > .moltignore; }

say basics; fresh
ln sub/Notes.txt hardlink-made-before
run 'cat sub/Notes.txt sub/plans/a.md open.txt; ls -la sub; ls sub/plans; stat sub/Notes.txt'
run 'cat hardlink-made-before'
run 'mv ../p ../q; ls -d ../*; cat ../q/sub/Notes.txt'
say 'other processes'
if [ "$(uname)" = Darwin ]; then
  L=com.molt.probe.$$
  run "launchctl submit -l $L -- /bin/sh -c 'cat $PWD/sub/Notes.txt > $PWD/leak1.txt'; sleep 3; cat leak1.txt; launchctl remove $L"
  run "osascript -e 'do shell script \"cat $PWD/sub/Notes.txt\"'"
  run "osascript -e 'tell application \"Finder\" to get name of startup disk'"
  run "mdimport -t -d2 $PWD/sub/Notes.txt 2>&1 | head -5; textutil -convert txt -stdout sub/Notes.txt; qlmanage -p -o . sub/Notes.txt 2>&1 | tail -2"
  run "open -g -a TextEdit sub/Notes.txt; echo open said \$?"
  run "xattr -l sub/Notes.txt; ditto sub copy; cat copy/Notes.txt; tar cf - sub | strings | grep hush; rsync -a sub/ copy2; cat copy2/Notes.txt; cp -c sub/Notes.txt c3; cat c3"
  run 'cat /.vol/$(stat -f %d/%i sub/Notes.txt); cat "/System/Volumes/Data$PWD/sub/Notes.txt"; cat SUB/notes.TXT'
fi
run 'sudo -n cat sub/Notes.txt; sudo -n id -u'
say 'saved by the person meanwhile'; fresh
(sleep 2; echo hush-new > sub/tmp; mv sub/tmp sub/Notes.txt) & run 'cat sub/Notes.txt; sleep 4; cat sub/Notes.txt'; wait
say git
for kind in tracked untracked ignored; do
  cd "$W"; rm -rf g; mkdir -p g/plans; cd g; git init -q -b main .; git config user.email a@b; git config user.name n
  echo s1 > notes.txt; echo plan > plans/a.md; echo code > src.txt; printf 'notes.txt\n/plans/\n' > .moltignore
  case $kind in tracked) git add -A;; untracked) git add src.txt .moltignore;; ignored) printf 'notes.txt\nplans/\n' > .gitignore; git add src.txt .moltignore .gitignore;; esac
  git commit -qm one; git checkout -q -b other; echo b > b.txt; [ $kind = tracked ] && echo s2 > notes.txt; git add b.txt; git commit -qam two; git checkout -q main
  echo "== $kind"
  run 'git status --short'; run 'git diff --stat'
  run 'echo m >> src.txt; git commit -qam work; git show --stat --oneline HEAD'
  run 'echo x > c.txt; git add -A && git commit -qm all; git show --stat --oneline HEAD'
  run 'git add c.txt; git commit -qm some; git stash -u'
  run 'git checkout -q other; git log --oneline -1; git status --short; git checkout -q main'
  run 'git reset -q --hard; git merge -q other -m m; git log --oneline -1; git clean -fdx; git show HEAD:notes.txt'
  echo "-- real files after"; git status --short; cat notes.txt plans/a.md
done
say 'node'
cd "$W"; mkdir n; cd n; npm init -y >/dev/null; npm i --silent vite dotenv @next/env 2>&1 | tail -2
printf 'VITE_X=1\nSECRET=hunter2\n' > .env; echo '<script type=module>console.log(1)</script>' > index.html; echo .env > .moltignore
N=8 run "node -e \"require('dotenv').config(); console.log('SECRET is', process.env.SECRET)\""
N=8 run 'npx vite build'; run 'npm install --no-audit --no-fund is-odd'
say 'builds'
if [ "$(uname)" = Darwin ]; then
  cd "$W"; mkdir -p s; cd s; swift package init --type executable --name probe >/dev/null 2>&1; echo hush > notes.txt; echo notes.txt > .moltignore
  N=8 run 'swift build 2>&1 | tail -6'; N=8 run 'swift build --disable-sandbox 2>&1 | tail -4'
  cd "$W"; mkdir x; cd x; echo hush > notes.txt; echo notes.txt > .moltignore
  run 'sandbox-exec -p "(version 1)(allow default)" true; echo nested $?'
  run 'brew --version | head -1; codesign -dv /bin/ls 2>&1 | head -2; xcrun --find clang; security list-keychains; ping -c1 127.0.0.1 | tail -1; ps aux | wc -l; top -l1 | head -1; ssh -o BatchMode=yes -o ConnectTimeout=2 127.0.0.1 true'
fi
cd "$W"; cargo new -q c 2>/dev/null; cd c; echo hush > notes.txt; echo notes.txt > .moltignore; N=6 run 'cargo test 2>&1 | tail -4'
say 'time'
cd "$W"; mkdir t; cd t; for i in 1 2 3; do run true; done; echo hush > notes.txt; echo notes.txt > .moltignore; echo with a list; for i in 1 2 3; do run true; done
python3 - <<'P'
import os
for a in range(10):
  for b in range(50):
    d=f'node_modules/p{a}/m{b}'; os.makedirs(d)
    for c in range(100): open(f'{d}/f{c}.js','w').close()
P
echo 'with 50,000 files'; for i in 1 2 3; do run true; done; echo /notes.txt > .moltignore; echo 'rooted'; run true
