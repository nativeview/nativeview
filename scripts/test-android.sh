#!/usr/bin/env bash
# Unified Android & Compose unit test runner.
# Runs all Android & Compose library subprojects in a single multi-project Gradle invocation
# (`gradle/test-settings.gradle.kts`) to avoid per-module JVM cold-starts and redundant builds.
#
# Usage:
#   ./scripts/test-android.sh                            # runs `testDebugUnitTest --parallel`
#   ./scripts/test-android.sh --no-daemon --console=plain
#   ./scripts/test-android.sh :nativeview-camera-android:testDebugUnitTest --stacktrace
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

# Prefer a HotSpot/JBR JDK over Eclipse OpenJ9 (see docs/UPSTREAM.md).
is_openj9() {
  local java_bin="$1"
  "$java_bin" -version 2>&1 | grep -qi "OpenJ9"
}

if [ -z "${JAVA_HOME:-}" ] || [ ! -x "${JAVA_HOME}/bin/java" ] || is_openj9 "${JAVA_HOME}/bin/java"; then
  for candidate in \
    "/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
    "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home" \
    "/Library/Java/JavaVirtualMachines/temurin-17.jdk/Contents/Home" \
    "/usr/lib/jvm/temurin-21-jdk-amd64" \
    "/usr/lib/jvm/temurin-21-jdk-arm64" \
    "/usr/lib/jvm/java-21-openjdk-amd64" \
    "/usr/lib/jvm/java-21-openjdk-arm64" \
    "/usr/lib/jvm/java-17-openjdk-amd64" \
    "/usr/lib/jvm/java-17-openjdk-arm64" \
    "/usr/lib/jvm/default-java"; do
    if [ -x "$candidate/bin/java" ] && ! is_openj9 "$candidate/bin/java"; then
      export JAVA_HOME="$candidate"
      break
    fi
  done
  if { [ -z "${JAVA_HOME:-}" ] || [ ! -x "${JAVA_HOME}/bin/java" ] || is_openj9 "${JAVA_HOME}/bin/java"; } \
    && [ "$(uname -s)" = "Darwin" ] && [ -x /usr/libexec/java_home ]; then
    mac_java="$(/usr/libexec/java_home 2>/dev/null || true)"
    if [ -n "$mac_java" ] && [ -x "$mac_java/bin/java" ] && ! is_openj9 "$mac_java/bin/java"; then
      export JAVA_HOME="$mac_java"
    fi
  fi
fi

if [ -n "${JAVA_HOME:-}" ]; then
  export PATH="$JAVA_HOME/bin:$PATH"
fi

if [ -z "${ANDROID_HOME:-}" ] && [ -z "${ANDROID_SDK_ROOT:-}" ]; then
  for candidate in \
    "$HOME/Library/Android/sdk" \
    "$HOME/Android/Sdk" \
    "/usr/local/lib/android/sdk"; do
    if [ -d "$candidate" ]; then
      export ANDROID_HOME="$candidate"
      break
    fi
  done
fi

# Default to `testDebugUnitTest` when callers pass only Gradle flags (or no arguments).
has_task_arg=0
has_settings_arg=0
has_project_dir_arg=0
skip_next=0
for arg in "$@"; do
  if [ "$skip_next" -eq 1 ]; then
    skip_next=0
    continue
  fi
  case "$arg" in
    -c|--settings-file)
      has_settings_arg=1
      skip_next=1
      ;;
    --settings-file=*)
      has_settings_arg=1
      ;;
    -p|--project-dir)
      has_project_dir_arg=1
      skip_next=1
      ;;
    --project-dir=*)
      has_project_dir_arg=1
      ;;
    -b|--build-file|-g|--gradle-user-home|-I|--init-script|-x|--exclude-task|--max-workers|--console|--warning-mode|-P|-D|--project-prop|--system-prop)
      skip_next=1
      ;;
    -*)
      ;;
    *)
      has_task_arg=1
      ;;
  esac
done

gradle_args=()
if [ "$has_settings_arg" -eq 0 ]; then
  gradle_args+=(-c "$REPO_ROOT/gradle/test-settings.gradle.kts")
fi
if [ "$has_task_arg" -eq 0 ]; then
  gradle_args+=(testDebugUnitTest)
fi
gradle_args+=(--parallel "$@")

# Run from $REPO_ROOT so Gradle's launcher loads root `gradle.properties` (`org.gradle.jvmargs`,
# `org.gradle.workers.max`) before spawning the daemon when using the unified settings file.
if [ "$has_settings_arg" -eq 0 ] && [ "$has_project_dir_arg" -eq 0 ]; then
  cd "$REPO_ROOT"
fi

exec "$REPO_ROOT/gradlew" "${gradle_args[@]}"
