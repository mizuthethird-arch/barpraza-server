# Every cargo command runs in the workspace container: nothing is installed on the host.
# A new command is a script in scripts/make/ or one folder below it: make <name of the script>.
RUN = docker compose run --rm workspace

TARGETS = shell build unit integration coverage fmt lint
SCRIPT_NAMES = $(basename $(notdir $(wildcard scripts/make/*.sh scripts/make/*/*.sh)))

# Lines that the tests of a crate must cover, in percent.
LIMIT = $(if $(filter identity gateway payments fiscal,$(m)),95,80)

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
run_tests = $(if $(1),$(RUN) cargo test -p $(m) $(addprefix --test ,$(1)),$(error $(m) has no $@ tests))

.PHONY: $(TARGETS)

shell:
	$(RUN) bash

build:
	$(RUN) cargo build --workspace

unit: $(TEST_DB)
	$(NEEDS_CRATE)$(call run_tests,$(UNIT_TESTS))

integration: $(TEST_DB)
	$(NEEDS_CRATE)$(call run_tests,$(INTEGRATION_TESTS))

coverage: $(TEST_DB)
	$(NEEDS_CRATE)$(RUN) cargo llvm-cov -p $(m) --fail-under-lines $(LIMIT)

fmt:
	$(RUN) cargo fmt

lint:
	$(RUN) cargo clippy --workspace --all-targets -- -D warnings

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
