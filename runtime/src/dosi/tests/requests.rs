//! Show failed deliveries to the person. Do not resend a Dosi request if a computer may have acted
//! on it.

use super::rig::*;
use crate::dosi::{Chat, chat::MAX_WAITING, store::Store};

/// How far a message got when the person takes it back.
#[derive(Clone, Copy)]
enum Got {
    Nowhere,
    OnItsWay,
    Refused,
    There,
}

#[tokio::test]
async fn a_message_that_was_taken_back_never_runs_and_takes_no_other_along() {
    let spoken = Some(DosiVoice::Soniox);
    for (voice, got) in [
        (None, Got::Nowhere),
        (spoken, Got::Nowhere),
        (spoken, Got::OnItsWay),
        (spoken, Got::Refused),
        (None, Got::There),
    ] {
        let (_net, mut studio, mut phone) = person();
        let begin = phone.submit("cancel me", &studio, voice).write;
        match got {
            Got::Nowhere => {
                phone.take_back("cancel me").unwrap();
                let rest = phone.accept(begin);
                phone.apply(rest);
            }
            Got::OnItsWay => {
                phone.accept(begin);
                phone.take_back("cancel me").unwrap();
                phone.reject(true);
            }
            Got::Refused => {
                phone.accept(begin);
                phone.reject(true);
                phone.take_back("cancel me").unwrap();
            }
            Got::There => {
                let rest = phone.accept(begin);
                phone.apply(rest);
                phone.take_back("cancel me").unwrap();
                phone.chat.take();
                phone.reject(true);
                assert!(phone.cancels());
                assert_eq!(phone.people(), ["cancel me"]);
                phone.restart();
            }
        }
        phone.ask("keep me", &studio);
        studio.catch_up().await;
        assert_eq!(studio.people(), ["keep me"]);
        let heard = ["cancel me", "keep me"].map(|text| studio.heard(text));
        assert_eq!(heard, [0, 1]);
        phone.nudge();
        assert!(phone.waiting().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn taking_a_message_back_needs_a_saved_withdrawal() {
    for arrived in [true, false] {
        let (_net, studio, mut phone) = person();
        let mut sent = phone.submit("keep", &studio, None);
        phone.submit("cancel", &studio, None);
        if arrived {
            phone.apply(std::mem::take(&mut sent));
        }
        phone.without_storage(|phone| {
            assert!(phone.take_back("cancel").is_err());
            assert!(phone.chat.take().write.is_none());
            assert_eq!(phone.waiting(), ["Studio", "Studio"]);
        });
        phone.take_back("cancel").unwrap();
        phone.tend();
        assert_eq!(phone.waiting(), ["Studio"]);
        if let Some(begin) = sent.write {
            phone.store(begin);
        }
        phone.restart();
        assert_eq!(phone.people(), ["keep"]);
    }
}

#[tokio::test]
async fn a_withdrawal_waits_until_the_new_log_of_the_server_was_read() {
    for arrived in [true, false] {
        let (net, studio, mut phone) = person();
        let sent = phone.submit("cancel me", &studio, None);
        if arrived {
            phone.apply(sent);
        }
        phone.chat.synced(phone.chat.generation(), Ok(lost()));
        phone.take_back("cancel me").unwrap();
        let reload = phone.chat.take();
        assert!(reload.write.is_none());
        phone.apply(reload);
        assert!(phone.waiting().is_empty() && phone.items().is_empty());
        let log = net.lock();
        let stopped = matches!(log.records.last(), Some((_, DosiRecord::Stop { .. })));
        assert_eq!((stopped, log.records.is_empty()), (arrived, !arrived));
    }
}

#[tokio::test]
async fn a_refused_message_comes_back_with_the_reason_and_makes_room_for_the_next() {
    let (_net, mut studio, mut phone) = person();
    for round in 1..=MAX_WAITING {
        let text = format!("refused {round}");
        let mut out = phone.submit(&text, &studio, None);
        if round == 1 {
            out = phone.accept(out.write);
        }
        assert!(matches!(out.write, Some(DosiRecord::Ask { .. })));
        phone.reject(false);
        assert!(phone.chat.take().snapshot);
        phone.act(Chat::retry_now);
        assert!(phone.waiting().is_empty());
        let items = phone.items();
        let [.., message, notice] = items.as_slice() else {
            panic!("the message is gone");
        };
        assert_eq!(people(std::slice::from_ref(message)), [text]);
        assert_eq!((&notice.turn, phone.returned()), (&message.turn, round));
    }
    phone.ask("hi", &studio);
    studio.catch_up().await;
    assert_eq!(studio.people(), ["hi"]);
}

#[tokio::test]
async fn offline_requests_recover_in_order_only_for_the_sending_account_and_device() {
    let (net, mut studio, mut phone) = person();
    phone.submit("one", &studio, None);
    phone.submit("two", &studio, None);
    phone.reject(true);
    let (user, device) = (phone.user, phone.device);
    for (other_user, other_device) in [(user, net.device()), (Uuid::now_v7(), device)] {
        (phone.user, phone.device) = (other_user, other_device);
        phone.restart();
        assert!(phone.items().is_empty());
    }
    assert!(net.lock().records.is_empty());
    (phone.user, phone.device) = (user, device);
    phone.restart();
    phone.restart();
    assert_eq!(phone.waiting(), ["Studio", "Studio"]);
    studio.catch_up().await;
    assert_eq!(studio.people(), ["one", "two"]);
    phone.nudge();
    assert!(phone.waiting().is_empty());
}

#[tokio::test]
async fn a_message_that_may_have_arrived_is_shown_as_uncertain_and_never_sent_again() {
    for arrived in [true, false] {
        let (net, mut studio, mut phone) = person();
        let begin = phone.submit("uncertain", &studio, None).write;
        let request = phone.accept(begin).write.unwrap();
        let turn = phone.items()[0].turn.clone();
        if arrived {
            phone.store(request.clone());
        }
        phone.submit("next", &studio, None);
        // The words stay on disk until it is saved that they came back.
        let mut outbox = Store::open(&phone.data()).outbox(phone.user, &phone.device.to_string());
        assert!(outbox.recovered(None).is_some());
        drop(outbox);
        for _ in 0..2 {
            phone.restart();
            assert_eq!(phone.people(), ["uncertain", "next"]);
            assert_eq!(phone.returned(), usize::from(!arrived));
        }
        studio.catch_up().await;
        assert_eq!(studio.people().len(), 1 + usize::from(arrived));
        if !arrived {
            // The receipt of the server comes late.
            phone.store(request);
            phone.nudge();
            assert_eq!(phone.waiting(), ["Studio"]);
            phone.restart();
            assert_eq!(phone.returned(), 0);
            assert!(phone.items().iter().any(|item| item.turn == turn));
        }
        assert_eq!(net.lock().asks().len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_typed_goes_before_this_device_saved_it() {
    let (net, studio, mut phone) = person();
    phone.without_storage(|phone| {
        let to = Some(studio.computer());
        assert!(phone.chat.send("draft", vec![], None, to, None).is_err());
        assert!(phone.chat.take().write.is_none());
        assert!(phone.items().is_empty());
    });
    let begin = phone.submit("only once", &studio, None).write;
    phone.without_storage(|phone| {
        assert!(phone.accept(begin).write.is_none());
        assert_eq!(phone.waiting(), ["Studio"]);
    });
    phone.chat.retry_now();
    assert!(phone.chat.take().write.is_some());
    phone.restart();
    assert_eq!(phone.returned(), 1);
    assert!(net.lock().asks().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_device_that_cannot_reach_the_server_says_so_and_goes_on_by_itself() {
    let (net, studio, mut phone) = person();
    phone.ask("First", &studio);
    phone.reopen();
    assert_eq!(phone.chat.take().read, Some(2));
    phone
        .chat
        .synced(phone.chat.generation(), Err(unanswered()));
    assert!(phone.chat.take().read.is_none());
    assert!(phone.has_problem());
    assert_eq!(phone.people(), ["First"]);
    phone.ask("Second", &studio);
    assert!(!phone.has_problem());
    phone.submit("Third", &studio, None);
    phone.reject(true);
    assert!(phone.chat.take().write.is_none());
    tokio::time::sleep_until(phone.chat.due().unwrap()).await;
    phone.tend();
    assert_eq!(net.lock().asks(), ["First", "Second", "Third"]);
}

#[tokio::test(start_paused = true)]
async fn after_the_server_lost_its_records_only_what_never_went_is_sent() {
    let (net, studio, mut phone) = person();
    phone.ask("Old", &studio);
    phone.submit("Uncertain", &studio, None);
    phone.submit("Next", &studio, None);
    let before = phone.chat.generation();
    net.lock().records.clear();
    phone.chat.synced(before, Ok(lost()));
    phone.without_storage(|phone| assert!(phone.chat.take().read.is_none()));
    assert!(phone.has_problem());
    phone.chat.written(before, Ok(3));
    assert!(phone.chat.take().write.is_none());
    phone.act(Chat::retry_now);
    assert_eq!(phone.people(), ["Old", "Uncertain", "Next"]);
    assert_eq!(phone.returned(), 2);
    assert!(!phone.has_problem());
    assert_eq!(net.lock().asks(), ["Next"]);
}

#[tokio::test]
async fn nothing_goes_to_a_computer_that_the_person_removed() {
    let (net, studio, mut phone) = person();
    let mut desk = Rig::shared(&net, phone.user, "Desk");
    phone.ask("arrived", &studio);
    let arrived = phone.items()[0].clone();
    phone.submit("private", &studio, None);
    phone.submit("kept one", &desk, None);
    phone.submit("kept two", &desk, None);
    phone.reject(true);
    net.lock().devices.remove(&studio.computer().device);
    for _ in 0..2 {
        phone.restart();
        assert_eq!(phone.returned(), 2);
        assert!(phone.items().contains(&arrived));
    }
    assert_eq!(net.lock().asks(), ["arrived", "kept one", "kept two"]);
    desk.catch_up().await;
    let input = desk.file("input");
    assert!(input.find("kept one").unwrap() < input.find("kept two").unwrap());
    assert!(!input.contains("arrived") && !input.contains("private"));
}

#[tokio::test]
async fn nothing_of_a_device_that_the_person_removed_runs() {
    let (net, mut studio, mut phone) = person();
    studio.busy().await;
    phone.nudge();
    phone.ask("What needs me?", &studio);
    studio.nudge();
    assert_eq!(studio.engine.snapshot().asks.len(), 1);
    net.lock().devices.remove(&phone.device.to_string());
    phone.ask("And now?", &studio);
    studio.nudge();
    studio.stop();
    studio.idle().await;
    assert!(studio.engine.snapshot().asks.is_empty());
    assert_eq!(studio.people(), ["slow please"]);
    assert_eq!(studio.heard("needs me") + studio.heard("And now"), 0);
}

#[tokio::test]
async fn a_new_chat_gives_back_what_nobody_took_in_the_old_one() {
    let text = "Review my text".to_owned();
    for (elsewhere, arrived) in [(false, false), (false, true), (true, false), (true, true)] {
        let (net, mut studio, mut phone) = person();
        let mut mac = Phone::new(&net, phone.user);
        let mut sent = phone.submit(&text, &studio, None);
        if arrived {
            phone.apply(std::mem::take(&mut sent));
        }
        if elsewhere {
            mac.renew();
            mac.renew();
            mac.ask("Meanwhile", &studio);
            phone.nudge();
        } else {
            phone.renew();
        }
        phone.apply(sent);
        for _ in 0..2 {
            assert_eq!(phone.people().len(), 1 + usize::from(elsewhere));
            assert_eq!(phone.people().last(), Some(&text));
            assert_eq!(notices(&phone.items()[1..], DosiTone::Unsent), 1);
            assert!(phone.waiting().len() == usize::from(elsewhere));
            phone.restart();
        }
        mac.nudge();
        mac.renew();
        phone.nudge();
        assert_eq!(phone.people(), [text.clone()]);
        assert!(!mac.people().contains(&text));
        phone.ask("New request", &studio);
        studio.catch_up().await;
        assert_eq!((studio.heard(&text), studio.heard("New request")), (0, 1));
        phone.nudge();
        phone.renew();
        phone.restart();
        assert!(phone.items().is_empty());
    }
}

#[tokio::test]
async fn every_device_follows_a_chat_that_was_started_without_the_server() {
    let (_net, mut studio, mut phone) = person();
    studio.send("First");
    studio.idle().await;
    phone.nudge();
    phone.submit("Never left", &studio, None);
    phone.chat.renew().unwrap();
    phone.chat.take();
    phone.restart();
    assert_eq!(phone.people(), ["Never left"]);
    phone.ask("Second", &studio);
    studio.catch_up().await;
    assert_eq!(studio.people(), ["Second"]);
}

#[tokio::test]
async fn a_message_that_waits_here_comes_back_when_it_cannot_run_any_more() {
    for renewed in [true, false] {
        let (net, mut studio, mut phone) = person();
        studio.send("First turn");
        studio.send("Review my queued text");
        assert_eq!(studio.queued(), 1);
        if renewed {
            phone.nudge();
            phone.renew();
            studio.nudge();
            assert!(!studio.engine.works());
        } else {
            studio.engine.turn_on(false).unwrap();
        }
        for _ in 0..2 {
            assert_eq!(studio.queued(), 0);
            assert_eq!(studio.people().last().unwrap(), "Review my queued text");
            assert_eq!(notices(&studio.items(), DosiTone::Unsent), 1);
            assert!(studio.engine.search("queued text").is_empty());
            studio.restart();
        }
        let records = json!(net.lock().records);
        assert!(!records.to_string().contains("queued text"));
    }
}

#[tokio::test]
async fn nothing_is_written_to_a_chat_that_the_server_lost() {
    let (_net, mut studio, _) = person();
    let question = studio.question().await;
    let generation = studio.engine.chat.generation();
    studio.engine.synced(generation, Ok(lost()));
    let later = studio.engine.send("Later", vec![], None, None, None);
    later.unwrap();
    assert!(studio.engine.renew().is_err());
    studio.engine.tick(Instant::now());
    assert_eq!(studio.queued(), 1);
    studio.engine.turn_on(false).unwrap();
    studio.engine.tick(Instant::now());
    assert!(studio.engine.chat.take().write.is_none());
    assert!(studio.items().contains(&question));
}

#[tokio::test]
async fn an_answer_for_another_computer_goes_until_its_receipt_or_comes_back_for_review() {
    let (net, mut studio, mut phone) = person();
    let question = studio.question().await;
    phone.nudge();
    let send = |phone: &mut Phone| {
        phone.chat.answer(&question.id, vec!["mine".into()])?;
        crate::Result::Ok(phone.chat.take().write)
    };
    let state = |phone: &Phone| {
        let answered = answered(&phone.items(), &question.id, "mine");
        (answered, phone.returned())
    };
    phone.without_storage(|phone| assert!(send(phone).is_err()));
    let first = send(&mut phone).unwrap();
    phone.reject(true);
    assert_eq!(state(&phone), (false, 0));
    phone.chat.retry_now();
    assert_eq!(phone.chat.take().write, first);
    phone.reject(false);
    assert_eq!(state(&phone), (false, 1));
    let lost = send(&mut phone).unwrap().unwrap();
    assert!(send(&mut phone).is_err());
    let writes = net.lock().records.len();
    phone.restart();
    // It can type keys, so only the person sends it again.
    assert_eq!(net.lock().records.len(), writes);
    assert_eq!(state(&phone), (false, 1));
    assert!(phone.people().contains(&"mine".to_owned()));
    phone.store(lost);
    phone.nudge();
    assert_eq!(state(&phone), (true, 0));
    phone.restart();
    assert_eq!(state(&phone), (true, 0));
}

#[tokio::test]
async fn a_new_chat_gives_back_an_answer_that_is_still_on_its_way() {
    let (_net, mut studio, mut phone) = person();
    let question = studio.question().await;
    phone.nudge();
    phone
        .chat
        .answer(&question.id, vec!["mine".into()])
        .unwrap();
    phone.reject(true);
    phone.chat.renew().unwrap();
    assert_eq!((phone.people(), phone.returned()), (vec!["mine".into()], 1));
}

#[tokio::test]
async fn a_receipt_owns_the_answer_even_when_read_and_write_complete_out_of_order() {
    for read_first in [true, false] {
        let (_net, mut studio, mut phone) = person();
        let question = studio.question().await;
        phone.nudge();
        phone.chat.answer(&question.id, vec!["web".into()]).unwrap();
        let answer = phone.chat.take().write.unwrap();
        if read_first {
            phone.store(answer);
            phone.nudge();
            phone.reject(true);
            assert!(phone.chat.take().write.is_none());
        } else {
            let turn = "earlier".to_owned();
            phone.store(DosiRecord::Stop { turn });
            let sequence = phone.store(answer);
            assert!(phone.written(sequence).read.is_some());
            phone.restart();
        }
        assert!(!phone.has_problem());
        let again = phone.chat.answer(&question.id, vec!["api".into()]);
        assert!(again.is_err());
    }
}
