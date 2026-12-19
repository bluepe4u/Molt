set -eu
base=https://github.com/microsoft/FreeHand/releases/download/v0.1.5
if [[ $RUNNER_OS == macOS ]]; then
    swiftc scripts/qualification/windows.swift -o target/windows
    if [[ $(uname -m) == arm64 ]]; then
        asset=Freehand-0.1.5-arm64-mac.zip
        digest=2664099d1ded30b06a7c1af46564128f5aef5ca1097cd2c4b2ca234e8232dff1
    else
        asset=Freehand-0.1.5-mac.zip
        digest=461330b625233599e79b378a61c998e10fb6289fba03406faa2efd0f637783bb
    fi
    curl -fsSL "$base/$asset" -o target/freehand.zip
    echo "$digest  target/freehand.zip" | shasum -a 256 -c -
    ditto -xk target/freehand.zip target/reference
    binary=$PWD/target/reference/Freehand.app/Contents/MacOS/Freehand
    system_profiler SPDisplaysDataType | grep Resolution || true
else
    curl -fsSL "$base/freehand-desktop_0.1.5_amd64.deb" -o target/freehand.deb
    echo '8dca7c486ace526dfb3828b4ba7b0e4c83cec694bea736cf3605bdd3f6eecec7  target/freehand.deb' | sha256sum -c -
    sudo apt-get install -y ./target/freehand.deb xvfb xdotool libgl1-mesa-dri
    binary=$(find /opt -iname freehand -type f -executable -not -path '*/resources/*' | head -1)
fi
test -x "$binary"
echo "REFERENCE=$binary" >> "$GITHUB_ENV"
