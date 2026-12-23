use super::*;

const BATCH_SIZE: usize = 100;
const MAX_BATCHES: usize = 100;
const REGISTRY_WINDOW: usize = 10;

// Resume by position in the filtered inventory, never by trusting a stored URL or name.
fn cursor(history: &[String], key: &str, count: usize) -> usize {
    history
        .iter()
        .rev()
        .filter_map(|line| line.strip_prefix(key))
        .find_map(|rest| rest.split_whitespace().next()?.parse().ok())
        .filter(|&n| n < count)
        .unwrap_or(0)
}

struct Output<'a> {
    rows: &'a mut Value,
    field: &'static str,
    sp: bool,
    log: &'a mut Vec<String>,
    changed: BTreeSet<usize>,
    matched: BTreeSet<usize>,
}

impl Output<'_> {
    fn apply(
        &mut self,
        i: usize,
        url: &str,
        cached: bool,
        facts: Facts,
        overwrite: bool,
    ) -> Result<()> {
        let changes = add(&mut self.rows[i], self.sp, facts, overwrite)?;
        let source = if cached { "cache:" } else { "" };
        for change in changes {
            self.changed.insert(i);
            self.log.push(format!(
                "{}[{i}].{change} source={source}{}",
                self.field,
                host(url)
            ));
        }
        Ok(())
    }

    fn batch<T: Into<Answer>>(
        &mut self,
        jobs: &[(usize, Lookup)],
        fetch: &mut Fetch<'_, T>,
    ) -> Result<bool> {
        let mut pending = BTreeMap::<String, Vec<usize>>::new();
        let mut requests = Vec::new();
        for (i, job) in jobs {
            let rows = pending.entry(job.request.to_string()).or_default();
            if rows.is_empty() {
                requests.push(&job.request);
            }
            rows.push(*i);
        }
        let mut body = json!({"requests":requests});
        let mut tokens = BTreeSet::new();
        // Keep the original request list unchanged on subsequent pages.
        for _ in 0..8 {
            let Ok(response) = fetch(BATCH, Some(&body)) else {
                return Ok(false);
            };
            let Answer { data, cached } = response.into();
            let Some(replies) = data["responses"].as_array() else {
                return Ok(false);
            };
            for reply in replies {
                // Results may arrive out of order. The returned version key can
                // be canonicalized, so match only the API's echoed input key.
                let Some(indices) = pending.remove(&reply["request"].to_string()) else {
                    continue;
                };
                let version = &reply["version"];
                if !version.is_object() {
                    continue;
                }
                for i in indices {
                    self.matched.insert(i);
                    self.apply(i, BATCH, cached, facts(host(BATCH), version, false), false)?;
                }
            }
            let token = text(&data["nextPageToken"]);
            if token.is_empty() {
                // Missing versions have an echoed request and no version. A
                // missing echo means the batch itself was incomplete.
                return Ok(pending.is_empty());
            }
            if token.len() > 4096 || !tokens.insert(token.to_owned()) {
                return Ok(false);
            }
            body["pageToken"] = json!(token);
        }
        Ok(false)
    }
}

pub fn enrich<T: Into<Answer>>(
    d: &mut Value,
    sp: bool,
    a: &Args,
    log: &mut Vec<String>,
    fetch: &mut Fetch<'_, T>,
) -> Result<()> {
    let field = if sp { "packages" } else { "components" };
    let filters = exclude::Filters::new(&a.exclude)?;
    let mut excluded = 0;
    let mut jobs = vec![];
    let mut omitted = 0;
    for (i, c) in list(&d[field]).iter().enumerate() {
        let u = url(c, sp);
        if render::non_registry(c, sp) {
            omitted += 1;
        } else if filters.excludes(u) {
            excluded += 1;
        } else if let Some(job) = plan(u) {
            jobs.push((i, job));
        } else {
            omitted += 1;
        }
    }
    let count = jobs.len();
    let history = doctor::history(d, sp);
    let start = cursor(&history, "online batch-next=", count);
    let end = count.min(start + MAX_BATCHES * BATCH_SIZE);
    let reg = cursor(&history, "online registry-next=", count);
    let stop = count.min(reg + REGISTRY_WINDOW);
    eprintln!("Excluded {excluded} packages by privacy filters");
    eprintln!("Skipped {omitted} non-registry, unsupported or unversioned packages");
    if count == 0 {
        eprintln!("Enriched 0 packages. No eligible packages left.");
        return Ok(());
    }
    if count > 1 {
        eprintln!("POST {BATCH} (ecosystem, name and version for licence, links and deprecation)");
    }
    for (pos, (i, job)) in jobs.iter().enumerate() {
        let batch = count > 1 && (start..end).contains(&pos);
        let registry = (reg..stop).contains(&pos);
        if !batch && !registry {
            continue;
        }
        let u = url(&d[field][*i], sp);
        if registry {
            let prefix = if batch {
                format!("POST {BATCH}, ")
            } else {
                String::new()
            };
            eprintln!(
                "{u} -> {prefix}GET {} (version and latest), fallback api.deps.dev/v3 and api.clearlydefined.io",
                host(&job.urls[0])
            );
        } else {
            eprintln!("{u} -> POST {BATCH}");
        }
    }
    if !a.yes {
        eprint!("Send these package names and versions? Type yes to continue: ");
        let mut s = String::new();
        std::io::BufRead::read_line(&mut std::io::stdin().lock().take(16), &mut s).map_err(err)?;
        if s.trim() != "yes" {
            return Err("cancelled".into());
        }
    }
    let mut output = Output {
        rows: &mut d[field],
        field,
        sp,
        log,
        changed: BTreeSet::new(),
        matched: BTreeSet::new(),
    };
    let mut failed = 0;
    let mut next = start;
    if count > 1 {
        for chunk in jobs[start..end].chunks(BATCH_SIZE) {
            if !output.batch(chunk, fetch)? {
                failed += 1;
                break;
            }
            next += chunk.len();
        }
    } else {
        next = count;
    }
    // A small rolling window gets registry-only evidence, plus a stable
    // per-version fallback if the experimental batch service is unavailable.
    let mut reg_next = reg;
    for (i, job) in &jobs[reg..stop] {
        let mut attempted = false;
        for (index, u) in job.urls.iter().enumerate() {
            if index == 2 && output.matched.contains(i) {
                continue;
            }
            if index == 3
                && (has_license(&output.rows[*i], sp)
                    || sp && present(&output.rows[*i]["licenseComments"]))
            {
                continue;
            }
            let response = match fetch(u, None) {
                Ok(data) => data,
                Err(e) => {
                    failed += 1;
                    if e == "request budget reached" {
                        break;
                    }
                    attempted = true;
                    continue;
                }
            };
            attempted = true;
            let Answer { data, cached } = response.into();
            output.apply(
                *i,
                u,
                cached,
                facts(host(u), &data, index == 1),
                a.overwrite && index < 2,
            )?;
        }
        if !attempted {
            break;
        }
        reg_next += 1;
    }
    let missing = jobs
        .iter()
        .filter(|(i, _)| !has_license(&output.rows[*i], sp))
        .count();
    let enriched = output.changed.len();
    eprintln!(
        "Enriched {enriched} of {count} eligible packages, {} unchanged, {} skipped, {missing} still without licence evidence.",
        count - enriched,
        omitted + excluded
    );
    if failed > 0 {
        eprintln!("Partial enrichment: {failed} unavailable requests or incomplete batches.");
    }
    if count > REGISTRY_WINDOW || next < count {
        output.log.push(format!(
            "online registry-next={} source=offline",
            reg_next % count
        ));
        output
            .log
            .push(format!("online batch-next={} source=offline", next % count));
    }
    if reg > 0 {
        eprintln!(
            "Resumed at registry offset {reg}. The first {reg} packages were outside this registry window."
        );
    }
    eprintln!(
        "{} batch lookups and {} registry checks left in this pass.",
        count - next,
        count - reg_next
    );
    if reg_next < count || next < count || failed > 0 || missing > 0 {
        eprintln!(
            "Continue with doctor on the saved output using --online, the same exclusions and a new -o file. A dry run saves no progress."
        );
    }
    Ok(())
}
