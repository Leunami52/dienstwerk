// Dienstwerk check-out (port of reports/templates/checkout.html). All values arrive formatted in view.json;
// the payload itself is attached to the PDF, and printed as QR codes on the last pages.
#let view = json("/view.json")

#set document(title: "Dienstwerk – Check-out Nr. " + str(view.number), author: "Dienstwerk")
#set text(font: "Liberation Sans", size: 8.5pt, lang: "de", fill: rgb("#111111"))
#set par(justify: false, leading: 0.5em)
#let muted = rgb("#666666")
#let footer-text(body) = text(size: 7.5pt, fill: rgb("#555555"), body)
#set page(
  paper: "a4",
  flipped: true,
  margin: (top: 14mm, left: 12mm, right: 12mm, bottom: 16mm),
  footer: context grid(
    columns: (1fr, auto, 1fr),
    align: (left, center, right),
    footer-text[Dienstwerk – Check-out Nr. #view.number (#view.kind_label), #view.created],
    footer-text[Seite #counter(page).display() von #counter(page).final().first()],
    footer-text[Prüfsumme #view.checksum],
  ),
)
#show heading.where(level: 1): set text(size: 15pt)
#show heading.where(level: 1): set block(below: 1mm)
#show heading.where(level: 2): it => block(
  width: 100%,
  above: 6mm,
  below: 2mm,
  stroke: (bottom: 0.5pt + rgb("#999999")),
  inset: (bottom: 1mm),
  sticky: true,
  text(size: 11pt, weight: "bold", it.body),
)
#let key(body) = text(font: "Liberation Mono", size: 7.5pt, body)

// A table in the style of the HTML version: grey header (repeated on every page), thin row lines.
#let data-table(columns, header, rows, numeric: (), size: none, fills: none, styles: none) = {
  let cell-align(x) = if x in numeric { right } else { left }
  set text(size: size) if size != none
  table(
    columns: columns,
    stroke: none,
    inset: (x: 1.2mm, y: 0.8mm),
    align: (x, y) => cell-align(x) + top,
    fill: (x, y) => if y == 0 { rgb("#eeeeee") } else if fills != none { fills.at(y - 1) } else { none },
    table.header(..header.map(h => table.cell(stroke: (bottom: 0.8pt + rgb("#333333")), strong(h)))),
    ..rows
      .enumerate()
      .map(((i, row)) => row.map(c => {
        let body = if styles != none and styles.at(i) == "removed" { text(fill: rgb("#777777"), strike(c)) } else { c }
        table.cell(stroke: (bottom: 0.3pt + rgb("#cccccc")), body)
      }))
      .flatten(),
  )
}

= Dienstwerk – Check-out Nr. #view.number

#block(below: 3mm, text(fill: rgb("#444444"))[
  Art: *#view.kind_label*#if view.kind == "combined" [ aus Check-out Nr. #view.sources.map(str).join(", ")]
  · erstellt #view.created#if view.device != "" [ auf „#view.device“]
  · #view.services.len() #if view.services.len() == 1 [Dienst] else [Dienste]
  #if view.show_changes [(neu #view.counts.new, geändert #view.counts.changed, gelöscht #view.counts.removed)]
])

== Dienste
#{
  let header = ("Nr.", "Datum", "Beginn", "Ort", "Zahler", "Betrag", "Abr.", "Status", "Anforderung", "bezahlt", "Notiz")
  let columns = (auto, auto, auto, 1fr, auto, auto, auto, auto, auto, auto, 1.3fr)
  if view.show_changes {
    header.push("Änderung")
    columns.push(auto)
  }
  let rows = view.services.map(s => {
    let row = (
      str(s.nr),
      s.date,
      s.time,
      s.venue,
      s.payer,
      s.fee,
      s.settlement,
      s.status,
      s.request,
      if s.payment == none { [] } else [#s.payment.date #text(fill: muted, key(s.payment.key))],
      s.note,
    )
    if view.show_changes { row.push(s.change) }
    row
  })
  let fills = view.services.map(s => if s.row == "changed" { rgb("#fff4c8") } else { none })
  let styles = view.services.map(s => s.row)
  data-table(columns, header, rows, numeric: (0, 5), fills: fills, styles: styles)
}

== Summen
#data-table(
  (auto, 1fr, auto, auto, auto, auto),
  ("Jahr", "Zahler", "Dienste", "Summe", "davon bar o. Formular", "bezahlt"),
  view.totals.map(t => (t.year, t.payer, str(t.count), t.total, t.cash, t.paid)),
  numeric: (2, 3, 4, 5),
  size: 8pt,
)

#if view.requests.len() > 0 [
  == Anforderungen
  #data-table(
    (auto, auto, 1fr, auto, auto, auto, 1fr),
    ("Nr.", "Zahler", "Zeitraum", "Status", "eingereicht", "Summe*", "Dienste*"),
    view.requests.map(r => (
      str(r.nr),
      r.payer,
      [#r.label #text(fill: muted)[(#r.form)]],
      r.status,
      r.submitted_on,
      r.total,
      r.services,
    )),
    numeric: (0, 5),
  )
]

#if view.payments.len() > 0 [
  == Zahlungen
  #data-table(
    (auto, auto, auto, auto, auto, 1fr, 1fr, 1fr),
    ("Schlüssel", "erhalten", "Betrag", "Art", "Zahler", "Referenz", "Dienste*", "Notiz"),
    view.payments.map(p => (key(p.key), p.received_on, p.amount, p.method, p.payer, p.reference, p.services, p.note)),
    numeric: (2,),
  )
]
#if view.requests.len() > 0 or view.payments.len() > 0 [
  #text(fill: muted)[\* nur die Dienste dieses Check-outs]
]

== Orte und Zahler
#data-table(
  (auto, 1fr, auto, auto, auto),
  ("Ort", "Bezeichnung", "Gemeinde", "Zahler", "Abrechnung"),
  view.venues.map(o => (o.name, o.full_name, o.municipality, o.payer, o.settlement)),
  size: 8pt,
)
#v(3mm)
#data-table(
  (auto, 1fr, auto),
  ("Zahler (Kurzname)", "Name", "Pfarre"),
  view.payers.map(p => (p.short, p.name, p.parent)),
  size: 8pt,
)

#for (index, codes) in view.qr_pages.enumerate() [
  #pagebreak()
  == Daten zur Wiederherstellung#if view.qr_pages.len() > 1 [ (#(index + 1)/#view.qr_pages.len())]
  #if index == 0 [
    #block(below: 4mm, text(size: 8pt, fill: rgb("#333333"))[
      Diese QR-Codes enthalten alle Daten dieses Check-outs. Zum Wiederherstellen in Dienstwerk unter
      _Import → Aus Check-out wiederherstellen_ diese Seiten als Scan oder Foto hochladen – oder die Codes mit dem
      Handy scannen und die Texte einfügen. Alle #codes.first().total Teile werden benötigt; die Reihenfolge ist egal.
    ])
  ]
  #grid(
    columns: (78mm,) * 3,
    column-gutter: 10mm,
    row-gutter: 6mm,
    ..codes.map(c => block(breakable: false, align(center)[
      #image("/" + c.file, width: 70mm, height: 70mm)
      #v(1mm, weak: true)
      #text(size: 8pt)[Check-out Nr. #view.number – Teil #c.part von #c.total]
    ]))
  )
]

#pdf.attach(
  view.attachment_name,
  read("/payload.json", encoding: none),
  mime-type: "application/json",
  description: "Dienstwerk Check-out Nr. " + str(view.number) + " – Daten zur Wiederherstellung",
)
