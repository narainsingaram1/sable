//! Drive Proving Grounds tasks with hand-written programs (no LLM) and grade
//! them with the app's own checker. Validates the app + observation + action
//! layers end to end.
//!
//! ```text
//! (cd proving-grounds && npm run build && npm start) &
//! cargo run --release -p sable-act --example scripted -- http://localhost:3100
//! ```

use std::time::Instant;

use sable_act::{Actor, ActorOptions, Expect, Op, Program};
use sable_cdp::Browser;

fn id(actor: &Actor, name: &str) -> String {
    let ir = actor.ir().expect("observed");
    ir.controls
        .iter()
        .find(|c| c.name == name)
        .or_else(|| ir.controls.iter().find(|c| c.name.contains(name)))
        .unwrap_or_else(|| {
            panic!(
                "no control {name:?}:\n{}",
                ir.render(&Default::default()).text()
            )
        })
        .id
        .clone()
}

fn text(t: &str) -> Expect {
    Expect {
        text: Some(t.into()),
        ..Default::default()
    }
}

async fn run(actor: &mut Actor, ops: Vec<Op>) {
    let r = actor.run(&Program { ops }).await;
    assert!(r.ok(), "{}\n{:#?}", r.summary(), r.steps);
    actor.observe().await.unwrap();
}

async fn grade(browser: &Browser, base: &str, task: &str, run_id: &str) -> serde_json::Value {
    let p = browser.new_page().await.unwrap();
    p.navigate(&format!("{base}/pg/check?task={task}&run={run_id}"))
        .await
        .unwrap();
    let v: serde_json::Value = p
        .evaluate("JSON.parse(document.body.innerText)")
        .await
        .unwrap();
    p.close().await.unwrap();
    v
}

#[tokio::main]
async fn main() {
    let base = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "http://localhost:3100".into());
    let browser = Browser::launch(Default::default()).await.unwrap();
    let tasks = [
        "ops-refund-full",
        "ops-ship",
        "ops-refund-popups",
        "ops-refund-redesign",
        "shop-add-variant",
        "shop-checkout-standard",
    ];
    // Order numbers the tasks reference (read from the instructions).
    let list = browser.new_page().await.unwrap();
    list.navigate(&format!("{base}/pg/tasks")).await.unwrap();
    let all: serde_json::Value = list
        .evaluate("JSON.parse(document.body.innerText)")
        .await
        .unwrap();
    list.close().await.unwrap();
    let instruction = |t: &str| -> String {
        all["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == t)
            .unwrap()["instruction"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let order_no = |t: &str| -> String {
        let s = instruction(t);
        let i = s.find('#').unwrap();
        s[i + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect()
    };

    let mut passed = 0;
    for task in tasks {
        let run_id = format!("scripted-{task}-{}", std::process::id());
        let page = browser.new_page().await.unwrap();
        let mut a = Actor::attach(page, ActorOptions::default()).await.unwrap();
        let t0 = Instant::now();
        a.navigate(&format!("{base}/pg/reset?task={task}&run={run_id}"))
            .await
            .unwrap();
        a.observe().await.unwrap();

        match task {
            "ops-refund-full" | "ops-refund-popups" | "ops-refund-redesign" | "ops-ship" => {
                let n = order_no(task);
                if task == "ops-refund-popups" {
                    // Dismiss the cookie banner and the newsletter modal first.
                    run(
                        &mut a,
                        vec![Op::WaitFor {
                            expect: Expect {
                                control: Some("No thanks".into()),
                                ..Default::default()
                            },
                            timeout_ms: Some(3000),
                        }],
                    )
                    .await;
                    let (no, rej) = (id(&a, "No thanks"), id(&a, "Reject non-essential"));
                    run(
                        &mut a,
                        vec![
                            Op::Click {
                                id: no,
                                confirm: false,
                            },
                            Op::Click {
                                id: rej,
                                confirm: false,
                            },
                        ],
                    )
                    .await;
                }
                let search = id(&a, "Search orders");
                run(
                    &mut a,
                    vec![
                        Op::Fill {
                            id: search,
                            text: n.clone(),
                        },
                        Op::Press {
                            key: "Enter".into(),
                        },
                        Op::WaitFor {
                            expect: Expect {
                                control: Some(format!("#{n}")),
                                ..Default::default()
                            },
                            timeout_ms: None,
                        },
                    ],
                )
                .await;
                let link = id(&a, &format!("#{n}"));
                run(
                    &mut a,
                    vec![
                        Op::Click {
                            id: link,
                            confirm: false,
                        },
                        Op::WaitFor {
                            expect: text(&format!("Order #{n}")),
                            timeout_ms: None,
                        },
                    ],
                )
                .await;
                match task {
                    "ops-ship" => {
                        let b = id(&a, "Mark as shipped");
                        run(
                            &mut a,
                            vec![Op::Click {
                                id: b,
                                confirm: false,
                            }],
                        )
                        .await;
                        let (carrier, tracking, save) = (
                            id(&a, "Carrier"),
                            id(&a, "Tracking number"),
                            id(&a, "Save shipment"),
                        );
                        run(
                            &mut a,
                            vec![
                                Op::Select {
                                    id: carrier,
                                    value: "UPS".into(),
                                },
                                Op::Fill {
                                    id: tracking,
                                    text: "1Z999AA10123456784".into(),
                                },
                                Op::Click {
                                    id: save,
                                    confirm: false,
                                },
                                Op::WaitFor {
                                    expect: text("Order marked as shipped"),
                                    timeout_ms: None,
                                },
                            ],
                        )
                        .await;
                    }
                    "ops-refund-redesign" => {
                        let more = id(&a, "More actions");
                        run(
                            &mut a,
                            vec![Op::Click {
                                id: more,
                                confirm: false,
                            }],
                        )
                        .await;
                        let item = id(&a, "Process refund");
                        run(
                            &mut a,
                            vec![Op::Click {
                                id: item,
                                confirm: true,
                            }],
                        )
                        .await;
                        let confirm = id(&a, "Confirm refund");
                        run(
                            &mut a,
                            vec![
                                Op::Click {
                                    id: confirm,
                                    confirm: true,
                                },
                                Op::WaitFor {
                                    expect: text("Refund issued"),
                                    timeout_ms: None,
                                },
                            ],
                        )
                        .await;
                    }
                    _ => {
                        let b = id(&a, "Refund");
                        run(
                            &mut a,
                            vec![Op::Click {
                                id: b,
                                confirm: true,
                            }],
                        )
                        .await;
                        let issue = id(&a, "Issue refund");
                        run(
                            &mut a,
                            vec![
                                Op::Click {
                                    id: issue,
                                    confirm: true,
                                },
                                Op::WaitFor {
                                    expect: text("Refund issued"),
                                    timeout_ms: None,
                                },
                            ],
                        )
                        .await;
                    }
                }
            }
            "shop-add-variant" => {
                let card = id(&a, "Trail Runner Shoes");
                run(
                    &mut a,
                    vec![
                        Op::Click {
                            id: card,
                            confirm: false,
                        },
                        Op::WaitFor {
                            expect: text("Add to cart"),
                            timeout_ms: None,
                        },
                    ],
                )
                .await;
                let (blue, size, add) = (id(&a, "Blue"), id(&a, "Size"), id(&a, "Add to cart"));
                run(
                    &mut a,
                    vec![
                        Op::Check {
                            id: blue,
                            checked: true,
                        },
                        Op::Select {
                            id: size,
                            value: "M".into(),
                        },
                        Op::Click {
                            id: add,
                            confirm: false,
                        },
                        Op::WaitFor {
                            expect: text("Added Trail Runner Shoes to cart"),
                            timeout_ms: None,
                        },
                    ],
                )
                .await;
            }
            "shop-checkout-standard" => {
                let go = id(&a, "Proceed to checkout");
                run(
                    &mut a,
                    vec![
                        Op::Click {
                            id: go,
                            confirm: false,
                        },
                        Op::WaitFor {
                            expect: text("Shipping address"),
                            timeout_ms: None,
                        },
                    ],
                )
                .await;
                let f = |a: &Actor, n: &str| id(a, n);
                let ops = vec![
                    Op::Fill {
                        id: f(&a, "Full name"),
                        text: "Ada Li".into(),
                    },
                    Op::Fill {
                        id: f(&a, "Email"),
                        text: "ada@example.test".into(),
                    },
                    Op::Fill {
                        id: f(&a, "Street address"),
                        text: "12 Harbor St".into(),
                    },
                    Op::Fill {
                        id: f(&a, "City"),
                        text: "Lisbon".into(),
                    },
                    Op::Fill {
                        id: f(&a, "ZIP / Postal code"),
                        text: "1100-001".into(),
                    },
                    Op::Select {
                        id: f(&a, "Country"),
                        value: "Portugal".into(),
                    },
                    Op::Click {
                        id: f(&a, "Continue to shipping"),
                        confirm: false,
                    },
                ];
                run(&mut a, ops).await;
                let (std_ship, cont) = (id(&a, "Standard"), id(&a, "Continue to payment"));
                run(
                    &mut a,
                    vec![
                        Op::Check {
                            id: std_ship,
                            checked: true,
                        },
                        Op::Click {
                            id: cont,
                            confirm: false,
                        },
                    ],
                )
                .await;
                let ops = vec![
                    Op::Fill {
                        id: id(&a, "Card number"),
                        text: "4242 4242 4242 4242".into(),
                    },
                    Op::Fill {
                        id: id(&a, "Expiry (MM/YY)"),
                        text: "12/30".into(),
                    },
                    Op::Fill {
                        id: id(&a, "CVC"),
                        text: "123".into(),
                    },
                    Op::Click {
                        id: id(&a, "Place order"),
                        confirm: true,
                    },
                    Op::WaitFor {
                        expect: text("is confirmed"),
                        timeout_ms: None,
                    },
                ];
                run(&mut a, ops).await;
            }
            _ => unreachable!(),
        }
        let g = grade(&browser, &base, task, &run_id).await;
        let pass = g["pass"].as_bool().unwrap_or(false);
        passed += pass as usize;
        println!(
            "{:<26} {:<5} {:>6.0} ms  {}",
            task,
            if pass { "PASS" } else { "FAIL" },
            t0.elapsed().as_secs_f64() * 1e3,
            g["detail"]
        );
        a.into_page().close().await.unwrap();
    }
    println!("\n{passed}/{} passed", tasks.len());
    browser.close().await.unwrap();
}
