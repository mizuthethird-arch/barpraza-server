# Every cargo command runs in the workspace container: nothing is installed on the host.
# A new command is a script in scripts/make/ or one folder below it: make <name of the script>.
# It runs with the number of the user who calls make, so target/ belongs to that user.
RUN = docker compose run --rm --user $(shell id -u):$(shell id -g) $(SUMMARY) workspace

# The file for the summary of a step on GitHub. The container knows it only when it gets both.
SUMMARY = $(if $(GITHUB_STEP_SUMMARY),--env GITHUB_STEP_SUMMARY --volume $(GITHUB_STEP_SUMMARY):$(GITHUB_STEP_SUMMARY))

TARGETS = shell build unit integration coverage fmt lint \
	ci-image ci-format ci-leaks ci-audit ci-unit ci-integration ci-smoke ci-e2e ci-blueprint
SCRIPT_NAMES = $(basename $(notdir $(wildcard scripts/make/*.sh scripts/make/*/*.sh)))

# Lines that the tests of a crate must cover, in percent. ci-coverage.sh names them too.
LIMIT = $(if $(filter identity gateway payments fiscal,$(m)),95,75)

# The test files of the crate m: tests/<name>.rs and tests/<name>/main.rs.
CRATE_DIR = $(firstword $(wildcard modules/$(m) crates/$(m) $(m)))
TEST_FILES = $(basename $(notdir $(wildcard $(CRATE_DIR)/tests/*.rs))) \
	$(notdir $(patsubst %/main.rs,%,$(wildcard $(CRATE_DIR)/tests/*/main.rs)))
UNIT_TESTS = $(filter unit_%,$(TEST_FILES))
INTEGRATION_TESTS = $(filter-out unit_% smoke,$(TEST_FILES))

# The tests need the test database as soon as there is a script that starts it.
TEST_DB = $(if $(wildcard scripts/make/test-db.sh scripts/make/*/test-db.sh),test-db)

NEEDS_CRATE = $(if $(m),,$(error use: make $@ m=<crate>))
# Without this check cargo would run every test when the list is empty.
run_tests = $(if $(1),$(RUN) cargo test --locked -p $(m) $(addprefix --test ,$(1)),$(error $(m) has no $@ tests))

# A file with the name of a word must not switch the word off.
.PHONY: $(TARGETS) FORCE

shell:
	$(RUN) bash

build:
	$(RUN) cargo build --workspace --locked

unit: $(TEST_DB)
	$(NEEDS_CRATE)$(call run_tests,$(UNIT_TESTS))

integration: $(TEST_DB)
	$(NEEDS_CRATE)$(call run_tests,$(INTEGRATION_TESTS))

# The image sets one thread. Here the tests use all, because ci-tests.sh runs them with one too.
coverage: $(TEST_DB)
	$(NEEDS_CRATE)$(RUN) env --unset=RUST_TEST_THREADS cargo llvm-cov --locked -p $(m) --fail-under-lines $(LIMIT)

fmt:
	$(RUN) cargo fmt

lint:
	$(RUN) cargo clippy --workspace --all-targets --locked -- -D warnings

# The words of the CI. ci-commits, ci-guards and ci-coverage run on the machine by the last rule.
ci-image:
	docker compose build workspace

ci-format:
	$(RUN) cargo fmt --check

ci-leaks:
	$(RUN) scripts/make/ci/ci-leaks.sh

ci-audit:
	$(RUN) scripts/make/ci/ci-audit.sh

ci-unit ci-integration ci-smoke ci-e2e:
	$(RUN) scripts/make/ci/ci-tests.sh $(@:ci-%=%)

# -P: a file unittest.py in this folder must not take the place of the real one.
ci-blueprint:
	python3 -P -m unittest discover -s blueprint/tools/tests

# make must not take the last rule to rebuild the Makefile.
Makefile: ;
# Runs the last rule also when a file or folder has the name of the word.
FORCE: ;

# The last rule: any other word runs the script of that name.
%: FORCE
	@set -- $(wildcard scripts/make/$@.sh scripts/make/*/$@.sh); \
	if [ $$# -eq 1 ]; then \
		./$$1; \
	elif [ $$# -eq 0 ]; then \
		echo "unknown word: $@"; \
		echo "words: $(sort $(TARGETS) $(SCRIPT_NAMES))"; \
		exit 2; \
	else \
		echo "$@ is in more than one place: $$*"; \
		exit 2; \
	fi
