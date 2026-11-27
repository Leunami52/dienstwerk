//! What the check-out PDF shows, computed from the payload alone (port of `view_model` in
//! `reports/checkout_pdf.py`). All values are formatted here, so the Typst template only arranges them.

use std::collections::BTreeMap;

use dienstwerk_core::domain::checkouts::{self, change_from_code, change_label};
use dienstwerk_core::domain::requests::period_label;
use dienstwerk_core::domain::restore::{RequestRow, ServiceRow};
use dienstwerk_core::domain::{Result, payments, rules, services};
use dienstwerk_core::types::{
    Cents, CheckoutChange, CheckoutKind, Date, FormType, PaymentMethod, ServiceStatus, Settlement,
};
use serde_json::{Value, json};

/// QR codes per page.
pub const QR_PER_PAGE: usize = 6;

fn date_de(iso: Option<&str>) -> String {
    iso.and_then(Date::parse_iso).map(|d| d.german()).unwrap_or_default()
}

fn weekday(iso: Option<&str>) -> String {
    iso.and_then(Date::parse_iso)
        .map(|d| rules::WEEKDAYS[d.weekday_index()].chars().take(2).collect())
        .unwrap_or_default()
}

fn cents(c: i64) -> String {
    Cents(c).to_string()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn request_status(status: &str) -> String {
    match status {
        "draft" => "Entwurf".to_owned(),
        "submitted" => "eingereicht".to_owned(),
        "void" => "verworfen".to_owned(),
        other => other.to_owned(),
    }
}

struct Request {
    row: RequestRow,
    services: Vec<i64>,
    total: i64,
}

struct Payment {
    row: Vec<Value>,
    services: Vec<i64>,
}

#[derive(Default)]
struct YearTotal {
    count: i64,
    sum: i64,
    cash: i64,
    paid: i64,
}

fn service_status(fee: i64, paid: bool, statuses: &[&str]) -> ServiceStatus {
    if fee == 0 {
        ServiceStatus::Settled
    } else if paid {
        ServiceStatus::Paid
    } else if statuses.contains(&"submitted") {
        ServiceStatus::Requested
    } else if statuses.contains(&"draft") {
        ServiceStatus::Draft
    } else {
        ServiceStatus::Open
    }
}

/// Local display time of a stored UTC timestamp: `27.11.2026 10:15`.
pub fn local_time(created_at: &str) -> String {
    created_at.parse::<jiff::Timestamp>().map_or_else(
        |_| created_at.to_owned(),
        |t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%d.%m.%Y %H:%M")
                .to_string()
        },
    )
}

/// One printed QR code.
#[derive(Debug, Clone)]
pub struct Code {
    pub file: String,
    pub part: usize,
    pub total: usize,
}

#[allow(clippy::too_many_lines)] // a one-to-one port of the Python view model, kept in its order
pub fn view_model(payload: &Value, device: &str, codes: &[Code]) -> Result<Value> {
    let co = &payload["co"];
    let number = co[0].as_i64().unwrap_or_default();
    let kind = CheckoutKind::parse(co[1].as_str().unwrap_or_default()).unwrap_or(CheckoutKind::Full);
    let rows = |key: &str| payload[key].as_array().cloned().unwrap_or_default();

    let mut pays: BTreeMap<String, Payment> = BTreeMap::new();
    let mut pay_order: Vec<String> = Vec::new();
    for z in rows("Z") {
        let key = text(&z[0]);
        pay_order.push(key.clone());
        pays.insert(
            key,
            Payment {
                row: z.as_array().cloned().unwrap_or_default(),
                services: Vec::new(),
            },
        );
    }
    let mut reqs: BTreeMap<i64, Request> = BTreeMap::new();
    let mut req_order: Vec<i64> = Vec::new();
    for r in rows("R") {
        let row = RequestRow::parse(&r)?;
        req_order.push(row.nr);
        reqs.insert(
            row.nr,
            Request {
                row,
                services: Vec::new(),
                total: 0,
            },
        );
    }

    let mut service_rows = Vec::new();
    let mut years: BTreeMap<(String, String), YearTotal> = BTreeMap::new();
    let mut counts: BTreeMap<CheckoutChange, usize> = BTreeMap::new();
    for raw in rows("S") {
        let s = ServiceRow::parse(&raw)?;
        let change = s
            .change
            .as_deref()
            .and_then(change_from_code)
            .unwrap_or(CheckoutChange::Unchanged);
        *counts.entry(change).or_default() += 1;
        let fee = s.fee.unwrap_or_default();
        let known: Vec<&Request> = s.requests.iter().filter_map(|(nr, _)| reqs.get(nr)).collect();
        let statuses: Vec<&str> = known
            .iter()
            .map(|r| r.row.status.as_deref().unwrap_or_default())
            .collect();
        let status = service_status(fee, s.payment.is_some(), &statuses);
        let live = known.iter().rev().find(|r| r.row.status.as_deref() != Some("void"));
        let request = live.map_or_else(String::new, |r| match r.row.submitted_on.as_deref() {
            Some(d) => format!("Nr. {}, {}", r.row.nr, date_de(Some(d))),
            None => format!("Nr. {}", r.row.nr),
        });
        let payment = s.payment.as_ref().and_then(|k| pays.get(k)).map_or(Value::Null, |p| {
            let date = date_de(p.row.get(1).and_then(Value::as_str));
            json!({"date": if date.is_empty() { "ja".to_owned() } else { date }, "key": text(&p.row[0])})
        });
        let row_style = if s.deleted {
            "removed"
        } else if kind == CheckoutKind::Delta && change == CheckoutChange::Changed {
            "changed"
        } else {
            ""
        };
        service_rows.push(json!({
            "nr": s.nr,
            "date": format!("{} {}", weekday(s.date.as_deref()), date_de(s.date.as_deref())),
            "time": s.time.clone().unwrap_or_default(),
            "venue": s.venue, "payer": s.payer.clone().unwrap_or_default(), "fee": cents(fee),
            "settlement": if s.settlement.as_deref() == Some("cash") { "bar" } else { "Formular" },
            "status": if s.deleted { "gelöscht" } else { services::status_label(status) },
            "request": request, "payment": payment, "note": s.note.clone().unwrap_or_default(),
            "change": change_label(change), "row": row_style,
        }));
        for (nr, amount) in &s.requests {
            if let Some(r) = reqs.get_mut(nr) {
                r.services.push(s.nr);
                r.total += amount;
            }
        }
        if let Some(p) = s.payment.as_ref().and_then(|k| pays.get_mut(k)) {
            p.services.push(s.nr);
        }
        if !s.deleted {
            let date = s.date.clone().unwrap_or_default();
            let year = date.get(..4).unwrap_or_default().to_owned();
            let t = years.entry((year, s.payer.clone().unwrap_or_default())).or_default();
            t.count += 1;
            t.sum += fee;
            t.cash += if s.settlement.as_deref() == Some("cash") {
                fee
            } else {
                0
            };
            t.paid += if status == ServiceStatus::Paid { fee } else { 0 };
        }
    }

    let join = |numbers: &[i64]| numbers.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
    let requests: Vec<Value> = req_order
        .iter()
        .filter_map(|nr| reqs.get(nr))
        .map(|r| {
            let form_type = FormType::parse(&r.row.form_type).unwrap_or(FormType::Month);
            let period = r.row.period.clone().unwrap_or_default();
            json!({
                "nr": r.row.nr, "payer": r.row.payer.clone().unwrap_or_default(),
                "label": period_label(form_type, &period, r.row.part, r.row.parts, r.row.seq),
                "form": match form_type { FormType::Quarter => "Quartal", FormType::TwoDay => "2 Tage", FormType::Month => "Monat" },
                "status": request_status(r.row.status.as_deref().unwrap_or_default()),
                "submitted_on": date_de(r.row.submitted_on.as_deref()), "total": cents(r.total), "services": join(&r.services),
            })
        })
        .collect();
    let payments_view: Vec<Value> = pay_order
        .iter()
        .filter_map(|k| pays.get(k))
        .map(|p| {
            let get = |i: usize| p.row.get(i).cloned().unwrap_or(Value::Null);
            let method = get(3).as_str().map(|m| {
                PaymentMethod::parse(m).map_or_else(|| m.to_owned(), |pm| payments::method_label(pm).to_owned())
            });
            let received = date_de(get(1).as_str());
            json!({
                "key": text(&get(0)),
                "received_on": if received.is_empty() { "unbekannt".to_owned() } else { received },
                "amount": cents(get(2).as_i64().unwrap_or_default()), "method": method.unwrap_or_default(),
                "payer": get(4).as_str().unwrap_or("mehrere"), "reference": text(&get(5)),
                "services": join(&p.services), "note": text(&get(6)),
            })
        })
        .collect();
    let venues: Vec<Value> = rows("V")
        .iter()
        .map(|o| {
            let settlement = o[4]
                .as_str()
                .and_then(Settlement::parse)
                .map_or("", rules::settlement_label);
            json!({"name": text(&o[0]), "full_name": text(&o[1]), "municipality": text(&o[2]), "payer": text(&o[3]),
                   "settlement": settlement})
        })
        .collect();
    let payers: Vec<Value> = rows("P")
        .iter()
        .map(|p| json!({"short": text(&p[0]), "name": text(&p[1]), "parent": text(&p[2])}))
        .collect();
    let totals: Vec<Value> = years
        .iter()
        .map(|((year, payer), t)| {
            json!({"year": year, "payer": payer, "count": t.count, "total": cents(t.sum), "cash": cents(t.cash),
                   "paid": cents(t.paid)})
        })
        .collect();
    let count = |c| counts.get(&c).copied().unwrap_or_default();
    let qr: Vec<Value> = codes
        .iter()
        .map(|c| json!({"file": c.file, "part": c.part, "total": c.total}))
        .collect();
    Ok(json!({
        "number": number, "kind": kind.as_str(), "kind_label": checkouts::kind_label(kind),
        "sources": co[3].as_array().cloned().unwrap_or_default(),
        "created": local_time(co[2].as_str().unwrap_or_default()), "device": device,
        "checksum": checkouts::snapshot_hash(payload).get(..16).unwrap_or_default(),
        "services": service_rows, "requests": requests, "payments": payments_view, "venues": venues, "payers": payers,
        "totals": totals, "show_changes": kind == CheckoutKind::Delta,
        "counts": {"new": count(CheckoutChange::New), "changed": count(CheckoutChange::Changed),
                   "removed": count(CheckoutChange::Removed)},
        "qr_pages": qr.chunks(QR_PER_PAGE).map(<[Value]>::to_vec).collect::<Vec<_>>(),
        "attachment_name": format!("dienstwerk-checkout-{number:04}.json"),
    }))
}
