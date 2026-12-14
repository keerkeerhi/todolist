#!/usr/bin/env bash
# 发版打包：版本 patch+1 -> 同步版本文件 -> 提交 -> 打 tag -> 推送 -> 输出发布页地址
# 用法: bash scripts/release.sh [--dry-run] [--no-push] [--allow-dirty]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/../../../.." && pwd)"
BUMP="$SCRIPT_DIR/bump_version.py"

DRY_RUN=0
NO_PUSH=0
ALLOW_DIRTY=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --no-push) NO_PUSH=1 ;;
    --allow-dirty) ALLOW_DIRTY=1 ;;
    *) echo "未知参数: $arg（可用: --dry-run --no-push --allow-dirty）" >&2; exit 2 ;;
  esac
done

cd "$PROJECT_DIR"
git rev-parse --git-dir >/dev/null 2>&1 || { echo "错误: $PROJECT_DIR 不在 git 仓库内" >&2; exit 2; }

if ! REMOTE_URL="$(git remote get-url origin 2>/dev/null)"; then
  echo "错误: 仓库未配置 origin 远程地址" >&2
  exit 2
fi
BRANCH="$(git symbolic-ref --short HEAD)"
VERSION_FILES=(package.json src-tauri/Cargo.toml src-tauri/tauri.conf.json)

# 未提交的已跟踪改动会让 tag 指向旧代码，默认中止
DIRTY="$(git status --porcelain -- "$PROJECT_DIR" | grep -v '^??' || true)"
if [ -n "$DIRTY" ] && [ "$ALLOW_DIRTY" -eq 0 ]; then
  echo "中止: 项目内有未提交的改动，tag 会指向最后一次提交，这些改动不会进包。" >&2
  echo "$DIRTY" >&2
  echo "确认要忽略时加 --allow-dirty。" >&2
  exit 3
fi

# 取本地与远端 tag 中最大的 vX.Y.Z，没有 tag 时以当前 package.json 版本作为首个版本
CURRENT_VERSION="$(python3 -c 'import json;print(json.load(open("package.json"))["version"])')"
LOCAL_TAGS="$(git tag -l 'v*' || true)"
REMOTE_TAGS="$(git -c core.sshCommand='ssh -o BatchMode=yes -o ConnectTimeout=8' ls-remote --tags --refs origin 2>/dev/null | awk -F/ '{print $NF}' || true)"
NEXT="$(python3 - "$LOCAL_TAGS" "$REMOTE_TAGS" "$CURRENT_VERSION" <<'PY'
import re, sys

pattern = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
versions = []
for line in (sys.argv[1] + "\n" + sys.argv[2]).splitlines():
    match = pattern.match(line.strip())
    if match:
        versions.append(tuple(int(part) for part in match.groups()))

if versions:
    major, minor, patch = max(versions)
    print(f"{major}.{minor}.{patch + 1}")
else:
    print(sys.argv[3])
PY
)"

echo "当前分支: $BRANCH"
echo "远端地址: $REMOTE_URL"
echo "新版本:   v$NEXT"
echo

if [ "$DRY_RUN" -eq 1 ]; then
  python3 "$BUMP" "$NEXT" --dry-run
  echo
  echo "[dry-run] 未写入文件、未提交、未打 tag、未推送。"
  exit 0
fi

python3 "$BUMP" "$NEXT"
echo

# 只提交版本文件；项目尚未纳入 git 时无法提交，如实提示
TRACKED=0
for file in "${VERSION_FILES[@]}"; do
  if git ls-files --error-unmatch "$file" >/dev/null 2>&1; then TRACKED=1; fi
done

if [ "$TRACKED" -eq 1 ]; then
  git add "${VERSION_FILES[@]}"
  if ! git diff --cached --quiet; then
    git commit -m "chore(release): v$NEXT"
    echo "已提交版本改动: chore(release): v$NEXT"
  fi
else
  echo "警告: 版本文件尚未纳入 git，tag 指向的提交不包含版本改动。"
  echo "      需要先把项目目录提交进仓库，否则流水线打出的包版本仍是旧的。"
fi

git tag -a "v$NEXT" -m "Release v$NEXT"
echo "已创建 tag: v$NEXT"

if [ "$NO_PUSH" -eq 1 ]; then
  echo "按 --no-push 跳过推送。"
else
  git push origin "$BRANCH"
  git push origin "v$NEXT"
  echo "已推送分支 $BRANCH 和 tag v$NEXT"
fi

# 由 remote 推导发布页与流水线地址
BASE_URL="$(printf '%s' "$REMOTE_URL" | sed -E 's#^git@([^:]+):#https://\1/#; s#^ssh://git@([^/]+)/#https://\1/#; s#\.git$##')"
case "$BASE_URL" in
  *github.com*)
    RELEASE_URL="$BASE_URL/releases"
    PIPELINE_URL="$BASE_URL/actions"
    ;;
  *gitlab*)
    RELEASE_URL="$BASE_URL/-/releases"
    PIPELINE_URL="$BASE_URL/-/pipelines"
    ;;
  *)
    RELEASE_URL="$BASE_URL/releases"
    PIPELINE_URL="$BASE_URL"
    ;;
esac

echo
echo "版本:   v$NEXT"
echo "仓库:   $BASE_URL"
echo "发布页: $RELEASE_URL"
echo "流水线: $PIPELINE_URL"