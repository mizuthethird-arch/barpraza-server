#!/usr/bin/env bash
# Runs every step of the workflow on this machine, on the merge of the branch with the newest dev.
# Only the last line `green: ...` proves a run. CI_DOCKERFILE=<file> takes the place of
# docker/workspace.Dockerfile while the image is built, for a machine behind a proxy.
set -euo pipefail
# With SHELLOPTS=allexport of the caller, every variable of this script would reach the steps.
set +a

# With GIT_DIR set, git in the copy would work on the repository of the caller.
unset "${!GIT_@}"

allowed_variables=(
    PATH HOME XDG_RUNTIME_DIR
    DOCKER_HOST DOCKER_CONTEXT DOCKER_CONFIG DOCKER_CERT_PATH DOCKER_TLS_VERIFY
    http_proxy https_proxy no_proxy HTTP_PROXY HTTPS_PROXY NO_PROXY
)
image_file=docker/workspace.Dockerfile
names=()
words=()
environment=()
red=0
table='| Step | Result | Seconds |
| --- | --- | --- |'

stop() { # <exit code> <message>
    echo "$2" >&2
    exit "$1"
}

clean_up() {
    # A second Ctrl-C must not stop the deletion.
    trap '' INT TERM HUP
    rm -rf "$folder"
}

refuse_early() {
    local changes
    changes=$(git --no-optional-locks status --porcelain --untracked-files=all) ||
        stop 2 "cannot read the state of the repository"
    if [ -n "$changes" ]; then
        stop 2 "not committed: commit first"
    fi
    if [ -n "$other_image" ] && { [ ! -f "$other_image" ] || [ ! -r "$other_image" ]; }; then
        stop 2 "CI_DOCKERFILE is not a file that can be read: $other_image"
    fi
    docker version > /dev/null 2>&1 || stop 2 "docker does not answer"
}

# The remote of the copy is not named origin: an origin without an address must not lead to it.
# GitHub has no hooks of the caller: one could repair the merge or stop it.
make_copy() {
    git clone --quiet --no-local --origin caller --config core.hooksPath=/dev/null . "$copy" ||
        stop 2 "cannot copy the repository"
}

fetch_dev() {
    local address options=(--quiet --no-tags)
    address=$(git remote get-url origin) || stop 2 "cannot read the newest dev"
    # A relative path counts from the folder of the caller, not from the copy.
    if [ -d "$address" ]; then
        address=$(realpath -- "$address")
    fi
    if [ "$(git -C "$copy" rev-parse --is-shallow-repository)" = true ]; then
        options+=(--unshallow)
    fi
    git -C "$copy" fetch "${options[@]}" -- "$address" refs/heads/dev ||
        stop 2 "cannot read the newest dev"
    dev=$(git -C "$copy" rev-parse FETCH_HEAD)
}

merge_into_dev() {
    local code=0
    if git merge-base --is-ancestor "$branch" "$dev"; then
        stop 2 "nothing to merge"
    fi
    git checkout --quiet --detach "$dev" || stop 2 "cannot merge"
    git -c user.name=ci -c user.email=ci@users.noreply.github.com -c commit.gpgsign=false \
        merge --quiet --no-ff --no-edit "$branch" || code=$?
    case $code in
    0) ;;
    1) stop 1 "conflict with dev" ;;
    *) stop 2 "cannot merge" ;;
    esac
}

# cp follows a link in the branch, also one inside a folder that stands at the place of the file,
# and would write into a file outside of the copy.
need_plain_image_file() {
    if [ -z "$other_image" ]; then
        return
    fi
    if [ ! -f "$image_file" ] || [ "$(realpath -m -- "$image_file")" != "$copy/$image_file" ]; then
        stop 2 "$image_file is not a plain file"
    fi
}

add_step() { # <name> <its line with run or uses>
    if [ -n "$1" ] && [[ $2 =~ ^run:\ make\ -f\ Makefile\ ([a-z][a-z0-9-]*)$ ]]; then
        names+=("$1")
        words+=("${BASH_REMATCH[1]}")
    elif [ -z "$1" ] || [[ $2 != "uses: actions/checkout@"* ]]; then
        stop 2 "cannot run the step ${1:-without a name}"
    fi
}

# Reads all steps before the first one starts. A second order or an unknown line in a step is
# added to its action, which then has a wrong form: nothing is left out in silence.
read_steps() {
    local lines line place=before name='' action=''
    mapfile -t lines < .github/workflows/ci.yml || stop 2 "cannot read the workflow"
    for line in "${lines[@]}"; do
        if [ "$place" = before ]; then
            if [[ $line =~ ^\ *steps:\ *$ ]]; then
                place=steps
            fi
            continue
        fi
        if [[ $line =~ ^\ *-(\ .*)?$ ]]; then
            line=${BASH_REMATCH[1]}
            if [ "$place" = step ]; then
                add_step "$name" "$action"
            fi
            place=step
            name=''
            action=''
        fi
        if [[ $line =~ ^\ *name:\ +(.*)$ ]]; then
            name=${name:-${BASH_REMATCH[1]}}
        elif [[ $line =~ ^\ *((run|uses):.*)$ ]]; then
            action+=${BASH_REMATCH[1]}
        elif [[ ! $line =~ ^\ *(#.*|[A-Za-z_-]+:.*)?$ ]]; then
            action+=" and a line that is not known"
        fi
    done
    if [ "$place" = step ]; then
        add_step "$name" "$action"
    fi
    if [ "${#words[@]}" -eq 0 ]; then
        stop 2 "the workflow has no step to run"
    fi
}

is_allowed() { # <name of a variable>
    local allowed
    for allowed in "${allowed_variables[@]}"; do
        if [ "$1" = "$allowed" ]; then
            return 0
        fi
    done
    return 1
}

# Other users of the machine can read the arguments of every program. So env gets only the names
# of what must go, and the allowed variables, such as a proxy with its password, are inherited.
# Bash does not list what it cannot use as a name, for example BASH_FUNC_make%%. `env -0` does.
# It writes into a file, because the exit code of a `< <(env -0)` is not always there to read.
read_environment() {
    local variable variables name list=$folder/variables
    env -0 > "$list" || stop 2 "cannot read the variables"
    mapfile -d '' -t variables < "$list" || stop 2 "cannot read the variables"
    for variable in "${variables[@]}"; do
        name=${variable%%=*}
        if ! is_allowed "$name"; then
            environment+=("--unset=$name")
        fi
    done
    environment+=(CI=true GITHUB_ACTIONS=true 'CI_END=HEAD^2' "GITHUB_STEP_SUMMARY=$summary")
}

run_step() { # <name> <word>
    local code=0 result=ok start=$SECONDS
    printf '\n== %s ==\n' "$1"
    : > "$summary"
    if [ "$2" = ci-image ] && [ -n "$other_image" ]; then
        cp "$other_image" "$image_file"
    fi
    env "${environment[@]}" make -f Makefile "$2" < /dev/null || code=$?
    if [ "$2" = ci-image ] && [ -n "$other_image" ]; then
        git checkout --quiet -- "$image_file"
    fi
    # A step can delete its summary. That is no reason to leave out the steps behind it.
    if [ -f "$summary" ]; then
        cat "$summary"
    fi
    if [ "$code" -ne 0 ]; then
        result="FAIL ($code)"
        red=$((red + 1))
    fi
    table+=$'\n'"| $1 | $result | $((SECONDS - start)) |"
}

other_image=${CI_DOCKERFILE:-}
note=''
if [ -n "$other_image" ]; then
    other_image=$(realpath -m -- "$other_image")
    note=' (image from CI_DOCKERFILE)'
fi
root=$(git rev-parse --show-toplevel) || stop 2 "this is not a repository"
cd "$root"
branch=$(git rev-parse --verify HEAD) || stop 2 "there is no commit"
refuse_early

folder=$(mktemp -d) || stop 2 "cannot make a folder"
# With a relative TMPDIR the path is relative too, and wrong after the cd into the copy.
folder=$(realpath -- "$folder")
trap clean_up EXIT
# A step can end with 0 after Ctrl-C. The run must still stop, and not be green.
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
# The name of the folder decides which volume of cargo is used.
copy=$folder/barpraza-server
summary=$folder/summary.md

make_copy
fetch_dev
cd "$copy"
merge_into_dev
need_plain_image_file
read_steps
read_environment
for i in "${!words[@]}"; do
    run_step "${names[$i]}" "${words[$i]}"
done

printf '\n%s\n' "$table"
if [ "$red" -ne 0 ]; then
    echo "red: $red of ${#words[@]} steps$note"
    exit 1
fi
echo "green: $branch on dev $dev$note"
