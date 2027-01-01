//! The steps come from the workflow, every one runs, and the table says how each one ended.

use std::fs::{self, File};

use saphyr::{LoadableYamlNode, YamlOwned};

use crate::planted::{
    Checked, HEADER, Planted, STEPS, WORKFLOW, assert_no_problems, repo_file, step_of, workflow,
    workflow_of,
};

fn names_of(rows: &[(String, String)]) -> Vec<&str> {
    rows.iter().map(|(name, _)| name.as_str()).collect()
}

#[test]
fn a_green_run_ends_with_0_a_table_and_both_commits() -> Checked {
    let planted = Planted::new("green")?;
    let run = planted.run()?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    let all_ok = STEPS.map(|(name, _)| (name.to_string(), "ok".to_string()));
    assert_eq!(run.rows()?, all_ok, "{}", run.text);
    assert_eq!(run.out.matches(HEADER).count(), 1, "{}", run.text);
    let (branch, dev) = (planted.head("caller")?, planted.head("origin")?);
    assert_eq!(run.last_line(), format!("green: {branch} on dev {dev}"));
    Ok(())
}

/// Every step runs, also after a red one.
#[test]
fn each_red_step_makes_the_run_red() -> Checked {
    let planted = Planted::new("red")?;
    let cases: [(&str, [&str; 3]); 5] = [
        ("the first", ["exit 3", "", ""]),
        ("the middle one", ["", "exit 2", ""]),
        ("the last", ["", "", "exit 1"]),
        ("two", ["exit 1", "", "exit 4"]),
        ("a killed one", ["", "kill -9 $$", ""]),
    ];
    let results: [[&str; 3]; 5] = [
        ["FAIL (3)", "ok", "ok"],
        ["ok", "FAIL (2)", "ok"],
        ["ok", "ok", "FAIL (1)"],
        ["FAIL (1)", "ok", "FAIL (4)"],
        ["ok", "FAIL (137)", "ok"],
    ];
    let mut problems = Vec::new();
    for ((what, lines), expected) in cases.iter().zip(results) {
        for ((_, word), lines) in STEPS.iter().zip(lines) {
            planted.step(word, lines)?;
        }
        let run = planted.run()?;
        let rows = run.rows()?;
        let found: Vec<&str> = rows.iter().map(|(_, result)| result.as_str()).collect();
        let red = expected.iter().filter(|result| **result != "ok").count();
        let last = format!("red: {red} of 3 steps");
        if run.code != Some(1) || found != expected || run.last_line() != last {
            problems.push(format!(
                "{what} is red: {found:?}, {:?}\n{}",
                run.code, run.text
            ));
        }
        if planted.calls()? != STEPS.map(|(_, word)| word) {
            problems.push(format!("{what} is red: not every step ran"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// The summary file is gone, so the script may fail itself. That is never a green run.
#[test]
fn an_error_in_the_middle_is_not_green() -> Checked {
    let planted = Planted::new("error-in-the-middle")?;
    planted.step("two", "rm \"$GITHUB_STEP_SUMMARY\"; exit 1")?;
    let run = planted.run()?;
    assert_ne!(run.code, Some(0), "{}", run.text);
    assert!(!run.text.contains("green:"), "{}", run.text);
    Ok(())
}

#[test]
fn a_step_that_deletes_its_summary_takes_no_step_away() -> Checked {
    let planted = Planted::new("deleted-summary")?;
    planted.step("two", "rm \"$GITHUB_STEP_SUMMARY\"")?;
    let run = planted.run()?;
    let words = STEPS.map(|(_, word)| word);
    assert_eq!(planted.calls()?, words, "{}", run.text);
    assert_eq!(run.code, Some(0), "{}", run.text);
    Ok(())
}

#[test]
fn a_step_that_reads_its_input_gets_nothing_and_takes_no_step_away() -> Checked {
    let planted = Planted::new("input")?;
    for (_, word) in STEPS {
        planted.step(word, "cat > \"$log/$word.input\"")?;
    }
    planted.write("input.txt", "the input of the caller\n")?;
    let input = File::open(planted.path("input.txt"))?;
    let run = planted.run_as(planted.script().stdin(input))?;
    assert_eq!(
        planted.calls()?,
        STEPS.map(|(_, word)| word),
        "{}",
        run.text
    );
    for (_, word) in STEPS {
        assert_eq!(planted.seen(word, "input")?, "", "the input of {word}");
    }
    Ok(())
}

#[test]
fn a_step_added_to_or_taken_out_of_the_workflow_shows_in_the_table() -> Checked {
    let planted = Planted::new("other-steps")?;
    let mut problems = Vec::new();
    let more = [STEPS[0], ("An added one", "added"), STEPS[1], STEPS[2]];
    for (what, steps) in [
        ("one more", &more[..]),
        ("one less", &STEPS[1..]),
        ("another order", &[STEPS[2], STEPS[0]]),
    ] {
        planted.commit("caller", WORKFLOW, &workflow(steps))?;
        let run = planted.run()?;
        let (names, words): (Vec<&str>, Vec<&str>) = steps.iter().copied().unzip();
        if names_of(&run.rows()?) != names || planted.calls()? != words {
            problems.push(format!("{what}: {}", run.text));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// The file of the copy counts: a step that only dev has runs too.
#[test]
fn a_step_that_only_dev_has_runs_too() -> Checked {
    let planted = Planted::new("step-of-dev")?;
    let steps = [&STEPS[..], &[("Of dev", "of-dev")]].concat();
    planted.commit("origin", WORKFLOW, &workflow(&steps))?;
    let run = planted.run()?;
    let calls = planted.calls()?;
    assert_eq!(calls, ["one", "two", "three", "of-dev"], "{}", run.text);
    Ok(())
}

/// The good steps before it do not start either, because all steps are read first.
#[test]
fn a_step_of_another_form_stops_the_run() -> Checked {
    let planted = Planted::new("other-form")?;
    let good = |name| step_of(name, "run: make -f Makefile one");
    let mut problems = Vec::new();
    for line in [
        "run: cargo test",
        "run: make two",
        "run: make -f Makefile two three",
        "run: make -f Makefile two || true",
        "run: |\n          make -f Makefile two",
        "run: make -f Makefile two\n          three",
        "uses: actions/cache@3d3c42e5aac5ba805825da76410c181273ba90b1",
    ] {
        let steps = [good("Before"), step_of("The odd one", line), good("After")];
        planted.commit("caller", WORKFLOW, &workflow_of(&steps.concat()))?;
        let run = planted.run()?;
        let message = "cannot run the step The odd one";
        for problem in planted.problems_of_stop(&run, 2, message)? {
            problems.push(format!("{line}: {problem}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// GitHub runs a step without a name too.
#[test]
fn a_step_of_another_form_without_a_name_stops_the_run() -> Checked {
    let planted = Planted::new("no-name")?;
    let steps = workflow(&STEPS) + "\n      - run: cargo test\n";
    planted.commit("caller", WORKFLOW, &steps)?;
    let run = planted.run()?;
    assert_no_problems(&planted.problems_of_stop(&run, 2, "cannot run the step")?);
    Ok(())
}

#[test]
fn a_workflow_without_steps_ends_with_2() -> Checked {
    let planted = Planted::new("no-steps")?;
    planted.commit("caller", WORKFLOW, &workflow(&[]))?;
    let run = planted.run()?;
    assert_no_problems(&planted.problems_of_stop(&run, 2, "")?);
    assert!(!run.text.contains("green:"), "{}", run.text);
    Ok(())
}

#[test]
fn the_real_workflow_shows_all_its_words_in_their_order() -> Checked {
    let text = fs::read_to_string(repo_file(WORKFLOW))?;
    let yaml = YamlOwned::load_from_str(&text)?.remove(0);
    let steps = yaml["jobs"]["ci"]["steps"].as_sequence();
    let steps = steps.ok_or("the workflow has no steps")?;
    let all = |key: &str| -> Vec<&str> {
        // The first step is the checkout.
        let steps = steps.iter().skip(1);
        steps.filter_map(|step| step[key].as_str()).collect()
    };
    let words: Vec<&str> = all("run")
        .iter()
        .filter_map(|run| run.strip_prefix("make -f Makefile "))
        .collect();
    assert!(words.len() >= 14, "only {words:?}");

    let planted = Planted::new("real-workflow")?;
    planted.commit("caller", WORKFLOW, &text)?;
    let run = planted.run()?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_eq!(planted.calls()?, words);
    assert_eq!(names_of(&run.rows()?), all("name"));
    Ok(())
}

#[test]
fn the_output_and_the_summary_of_each_step_are_printed() -> Checked {
    let planted = Planted::new("summary")?;
    for (_, word) in STEPS {
        planted.step(
            word,
            "echo \"summary of $word\" >> \"$GITHUB_STEP_SUMMARY\"",
        )?;
    }
    planted.step(
        "two",
        "echo \"summary of $word\" >> \"$GITHUB_STEP_SUMMARY\"; exit 1",
    )?;
    let run = planted.run()?;
    let mut problems = Vec::new();
    for (_, word) in STEPS {
        for line in [format!("output of {word}"), format!("summary of {word}")] {
            let count = run.text.lines().filter(|found| *found == line).count();
            if count != 1 {
                problems.push(format!("{count} times {line:?}: {}", run.text));
            }
        }
        let before = planted.seen(word, "summary")?;
        if !before.is_empty() {
            problems.push(format!("{word} starts with a summary: {before}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

#[test]
fn odd_names_and_a_summary_without_a_line_end_keep_the_table() -> Checked {
    let planted = Planted::new("odd-names")?;
    let names = ["100 %s of * and $HOME", "a \\n in   it", "it's `last`"];
    let steps = [(names[0], "one"), (names[1], "two"), (names[2], "three")];
    planted.commit("caller", WORKFLOW, &workflow(&steps))?;
    planted.step("three", "printf 'no line end' >> \"$GITHUB_STEP_SUMMARY\"")?;
    let run = planted.run()?;
    assert_eq!(names_of(&run.rows()?), names, "{}", run.text);
    Ok(())
}
