use super::*;
use crate::builtins::testkit::{fails, ok};

#[test]
fn values_cross_to_a_job_and_back_whole() {
    let mut map = Map::table();
    map.insert("k", Value::list(vec![Value::Int(1), Value::Float(2.5), Value::Bool(true), Value::Null]));
    let values = vec![
        Value::Str("text".into()),
        Value::map(map),
        Value::Date(crate::clock::Date { ms: 1_772_719_629_250, offset: -60 }),
        Value::Span(90.5),
        Value::Version(vec![1, 2, 3]),
    ];
    for value in values {
        assert_eq!(Plain::from(&value).value(), value);
    }
    let block = crate::parser::parse("echo hi").unwrap();
    let Value::Block(back) = Plain::Block(block.source.clone()).value() else { panic!("a block") };
    assert_eq!(back.source, block.source);
    assert!(matches!(Plain::Block("{ unclosed".into()).value(), Value::Str(_)));
}

#[test]
fn a_job_runs_on_its_own_and_its_output_is_received() {
    assert_eq!(
        ok("let j = (job start --name one --using {x: 5} --args ([2, 3]) \"params(a, b)\\nprint printed\\n\\$a + \\$b + \\$x\\n'last'\")\necho $j.Id $j.Name $j.PSJobTypeName $j.Location\njob wait $j | get State\njob receive --keep $j\njob receive $j\necho (job get --id $j.Id).HasMoreData"),
        "1 one BackgroundJob localhost\nCompleted\nprinted\n10\nlast\nprinted\n10\nlast\nfalse\n"
    );
    // (A background job takes two ids, a thread job one)
    assert_eq!(ok("let a = (job start \"1\"); let b = (job start --thread \"2\"); let c = (job start \"3\"); echo $a.Id $b.Id $c.Id $b.Name $b.Location; job get | count; job wait $a $b $c | job remove; job get | count"), "1 3 4 Job3 PowerShell\n3\n0\n");
}

#[test]
fn a_failing_job_says_why_when_received() {
    assert_eq!(fails("let j = (job start \"error boom\")\njob wait $j | ignore\njob receive $j"), "job: boom\n");
    assert_eq!(ok("let j = (job start \"throw 'stop'\")\n(job wait $j).State"), "Failed\n");
    assert_eq!(fails("let j = (job start \"let x = (\")\njob receive --wait $j").lines().count(), 1);
}

#[test]
fn a_running_job_is_stopped_and_removed_only_when_asked() {
    assert_eq!(ok("let j = (job start \"while true { let x = 1 }\")\n(job get --id $j.Id).State\n(job wait --timeout 0 $j) == null\njob stop --passthru $j | get State\njob remove $j\njob get | count"), "Running\ntrue\nStopped\n0\n");
    assert_eq!(
        fails("let j = (job start \"while true { let x = 1 }\")\njob remove $j"),
        "job: The command cannot remove the job with the job ID 1 because the job is not finished. To remove the job, first stop the job, or use the Force parameter. (Parameter 'Job')\n"
    );
    assert_eq!(ok("let j = (job start \"while true { let x = 1 }\")\nlet k = (job start \"'done'\")\n(job wait --any $j $k).Id\njob remove --force $j $k\njob get | count"), "3\n0\n");
}

#[test]
fn jobs_not_there_are_said() {
    assert_eq!(fails("job wait 9"), "job: The command cannot find a job with the job ID 9.\n");
    assert_eq!(fails("job get --id 9"), "job: The command cannot find a job with the job ID 9. Verify the value of the Id parameter and then try the command again.\n");
    assert_eq!(fails("job start"), "job: start needs a script\n");
    assert_eq!(fails("job pause"), "job: no action 'pause' (start, get, wait, receive, stop or remove)\n");
    assert_eq!(ok("let j = (job start --name named \"'n'\")\njob receive --wait --name 'nam*' --auto-remove\njob get | count"), "n\n0\n");
}

/// The job's thread, taken from the shell to wait for its end.
fn thread_of(shell: &mut crate::shell::Shell) -> std::thread::JoinHandle<()> {
    shell.jobs[0].handle.take().expect("the job's thread")
}

/// Stopping a job set its shell's interrupt, which the shell clears when it sees it, so the job then read the
/// interruption as a failure of its own: a job stopped mid-statement was said to have failed with "Interrupted", and
/// one that went on (its loop catching the interruption) ran its next statements too.
#[test]
fn a_stopped_job_is_stopped_not_failed() {
    let (mut shell, out, err) = crate::testing::shell_in(&crate::testing::temp_dir("job-stop"), crate::system::played::Played::default());
    assert_eq!(shell.run_source("let j = (job start \"print started\\nwhile true { let x = 1 }\\nprint after\")"), 0);
    // (Stopped once it's in its loop)
    while shell.jobs[0].items.lock().unwrap().is_empty() {
        std::thread::yield_now();
    }
    assert_eq!(shell.run_source("job stop $j"), 0);
    thread_of(&mut shell).join().unwrap();
    assert_eq!(shell.run_source("job receive $j\n(job get --id $j.Id).State"), 0);
    assert_eq!((out.text().as_str(), err.text().as_str()), ("started\nStopped\n", ""));
}

/// A shell let go with its jobs running (a program that built the shell in, ending one) left their threads running
/// scripts no one could see or stop.
#[test]
fn a_shells_jobs_stop_when_it_ends() {
    let (mut shell, _, _) = crate::testing::shell_in(&crate::testing::temp_dir("job-drop"), crate::system::played::Played::default());
    assert_eq!(shell.run_source("job start \"while true { sleep 0.01 }\" | ignore"), 0);
    let thread = thread_of(&mut shell);
    drop(shell);
    thread.join().unwrap();
}

/// A job running a program waited for it with nothing to end it: stopping the job, or letting its shell go, left the
/// program (a server, a watcher) running on, and the job's thread with it.
#[test]
fn a_stopped_or_dropped_jobs_program_is_ended() {
    for drop_shell in [false, true] {
        let started = Arc::new(AtomicBool::new(false));
        let running = started.clone();
        // (A program that runs until it's ended: without a way to end it, it says so and exits at once)
        let played = crate::system::played::Played::default().with("serve", move |spawn, _, out, _| {
            let Some(cancel) = &spawn.cancel else {
                let _ = out.write_all(b"no way to end it\n");
                return 99;
            };
            running.store(true, Ordering::SeqCst);
            while !cancel.is_cancelled() {
                std::thread::yield_now();
            }
            0
        });
        let played = Arc::new(played);
        let (mut shell, out, err) = crate::testing::shell_in(&crate::testing::temp_dir("job-program"), crate::system::played::Played::default());
        shell.system = played.clone();
        assert_eq!(shell.run_source("let j = (job start \"serve\\nprint after\")"), 0);
        while !started.load(Ordering::SeqCst) && !shell.jobs[0].done.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        let thread = thread_of(&mut shell);
        if drop_shell {
            drop(shell);
            thread.join().unwrap();
        } else {
            assert_eq!(shell.run_source("job stop $j"), 0);
            thread.join().unwrap();
            assert_eq!(shell.run_source("job receive $j\n(job get --id $j.Id).State"), 0);
            assert_eq!((out.text().as_str(), err.text().as_str()), ("Stopped\n", ""));
        }
        assert_eq!(*played.ended.lock().unwrap(), ["serve"], "dropped: {drop_shell}");
    }
}

/// `job wait --timeout` counted the time on this computer's own clock, where every other wait counts the computer's
/// the shell is given: a played computer's timeout took real seconds, and its clock didn't move.
#[test]
fn a_wait_times_out_by_the_computers_clock() {
    let script = "let j = (job start \"while true { let x = 1 }\")\nlet before = (date)\n(job wait --timeout 2 $j) == null\n((date) - $before).TotalSeconds >= 2\njob stop $j";
    assert_eq!(ok(script), "true\ntrue\n");
}
