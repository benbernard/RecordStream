# Group records into sessions with collate

A session is a clump of successive events. This uses the existing collate
clumper interface, which can feed arbitrary aggregators or return each
original row with a session ID using --no-bucket.

```text
Usage: session,<time>,<gap>[,<field>]
   Number sessions from one within each parent group. Start a new
   session only when the gap between adjacent timestamps exceeds gap.
   Time is a concrete numeric key spec. The default field is session.

recs collate -k user -c session,t,5 -a events=count
recs collate -k user -c session,t,5,visit --no-bucket
```

Place parent keys before the session clumper. Keys after it group events within each session. Without a parent
the stream has one clock. Compare successive finite JSON numbers in input
order within each parent, including across files. Use the same units for
time and gap. Gap must be a finite nonnegative JSON number. Equal times
and gaps exactly equal to the threshold stay in the same session. A missing,
nonnumeric or decreasing timestamp is an error. Use safe integer time
units for exact comparisons. Reject a preexisting session field. The output
field is a literal top-level name. A leading @, ! or # is invalid. An omitted or empty field defaults to session. Empty input emits no rows.

The session ID is available both in the grouping keys and in each event.
Emit completed groups as gaps arrive, then flush active sessions in parent
order at EOF. Under --no-bucket, records retain order within a session,
but interleaved parents may finish in different order. As with other
clumpers, --adjacent and --size reset state on parent eviction. In normal
bucket mode an aggregate such as count requires one accumulator per active
parent. --no-bucket retains the events for each active session until it closes.

The time key is literal. If an earlier snippet matched `t` to `ts`,
`session,t,5` still compares the values of `t`.
