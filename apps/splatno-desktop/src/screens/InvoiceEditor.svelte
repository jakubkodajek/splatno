<script lang="ts">
  import { tick } from "svelte";
  import Icon from "../components/Icon.svelte";
  // Draft editor on the left, PDF preview on the right. Issued invoices
  // open read-only. Totals come from core (preview_totals) as the user types.
  import ErrorBox from "../components/ErrorBox.svelte";
  import MovementInfo from "../components/MovementInfo.svelte";
  import PaymentSuggestions from "../components/PaymentSuggestions.svelte";
  import StatusLabel from "../components/StatusLabel.svelte";
  import TagPicker from "../components/TagPicker.svelte";
  import { blankLine } from "../lib/actions";
  import { api } from "../lib/api";
  import { date, decimalToInput, localToday, minorToInput, money, timestamp } from "../lib/format";
  import { i18n, issueMessage } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type {
    CommandError,
    Contact,
    DraftForm,
    EmailText,
    InvoiceDetail,
    InvoicePayments,
    Issue,
    Tag,
    TotalsPreview,
    TripForm,
    Uuid,
  } from "../lib/types";

  let { id }: { id: Uuid } = $props();

  const PREVIEW_DELAY_MS = 250;
  /** Mirrors MAX_TAGS_PER_INVOICE in crates/splatno-core/src/domain/tag.rs. */
  const MAX_TAGS = 3;

  let detail = $state<InvoiceDetail | null>(null);
  let form = $state<DraftForm | null>(null);
  let contacts = $state<Contact[]>([]);
  let totals = $state<TotalsPreview | null>(null);
  let lineIssues = $state<Issue[]>([]);
  let error = $state<CommandError | null>(null);
  let dirty = $state(false);
  let busy = $state(false);
  /** The failed action was issuing, not saving. */
  let issuing = $state(false);
  /** The invoice is being issued as it is stored: text typed now would be
   *  left out of it for good, so the form takes none. */
  let sealed = $state(false);
  let confirming = $state<"issue" | "delete" | "leave" | null>(null);
  /** Where the user was going when asked about unsaved changes. */
  let leaving: (() => void) | null = null;
  /** Where the user was going while an action ran; decided when it ends. */
  let waiting: (() => void) | null = null;
  let leaveButton: HTMLButtonElement | undefined = $state();
  let errorBox: ErrorBox | undefined = $state();
  let paidOn = $state(localToday());
  let pages = $state<string[]>([]);
  let previewError = $state<CommandError | null>(null);
  let email = $state<EmailText | null>(null);
  let allTags = $state<Tag[]>([]);
  let tagError = $state<CommandError | null>(null);
  let tagErrorBox: ErrorBox | undefined = $state();
  let savingTags = $state(false);
  let reminder = $state<EmailText | null>(null);
  let deliveredOn = $state(localToday());
  let notice = $state<string | null>(null);
  let payments = $state<InvoicePayments | null>(null);
  let paymentsError = $state<CommandError | null>(null);
  let trip = $state<TripForm | null>(null);
  let tripError = $state<CommandError | null>(null);
  let tripErrorBox: ErrorBox | undefined = $state();

  const m = $derived(i18n.m.editor);
  const invoice = $derived(detail?.invoice ?? null);
  const isDraft = $derived(invoice?.status === "draft");
  const currency = $derived(form?.currency ?? invoice?.currency ?? "CZK");
  const formContact = $derived(contacts.find((c) => c.id === form?.contact_id) ?? null);

  function formFrom(d: InvoiceDetail): DraftForm {
    const inv = d.invoice;
    return {
      contact_id: inv.contact_id,
      issue_date: inv.issue_date,
      taxable_supply_date: inv.taxable_supply_date,
      due_days: inv.due_days,
      currency: inv.currency,
      language: inv.language,
      note: inv.note,
      due_from_delivery: inv.due_from_delivery,
      email_note: inv.email_note,
      lines: inv.lines.map((l) => ({
        description: l.description,
        quantity: decimalToInput(l.quantity),
        unit: l.unit,
        unit_price: minorToInput(l.unit_price),
        vat_rate: decimalToInput(l.vat_rate),
      })),
    };
  }

  /** Shows the invoice as it is stored; fails if it cannot be read, so that
   *  `run` shows why. `sent` is the form a save has just stored. What was
   *  typed since stays, still unsaved. */
  async function reload(sent?: DraftForm): Promise<void> {
    detail = await api.getInvoice(id);
    dirty = !!sent && JSON.stringify($state.snapshot(form)) !== JSON.stringify(sent);
    if (!dirty) form = formFrom(detail);
    deliveredOn = detail.invoice.delivered_on ?? localToday();
    error = null;
    loadPreview();
    await loadPayments();
  }

  /** `reload` outside `run`. */
  async function load(): Promise<void> {
    try {
      await reload();
    } catch (e) {
      error = e as CommandError;
    }
  }

  /** Bank payments of an issued invoice: linked ones and suggestions. */
  async function loadPayments(): Promise<void> {
    if (!detail || detail.invoice.status === "draft") return;
    try {
      payments = await api.invoiceBankPayments(id);
      paymentsError = null;
    } catch (e) {
      payments = null;
      paymentsError = e as CommandError;
    }
  }

  $effect(() => {
    load();
    api.listContacts("").then((c) => (contacts = c)).catch(() => {});
    api
      .listTags()
      .then((t) => (allTags = t))
      .catch((e: CommandError) => (tagError = e));
  });

  // Tags are not printed: they save at once, on drafts and issued invoices,
  // and leave the draft form (and its unsaved changes) alone.
  async function setTags(ids: number[]): Promise<void> {
    if (!detail || savingTags) return;
    // One save at a time: a second click builds on the saved selection.
    savingTags = true;
    try {
      detail.tags = await api.setInvoiceTags(id, ids);
      tagError = null;
      refresh.bump();
    } catch (e) {
      tagError = e as CommandError;
      await tick();
      tagErrorBox?.focus();
    } finally {
      savingTags = false;
    }
  }

  // Recompute totals in core shortly after the lines change.
  $effect(() => {
    if (!form) return;
    const lines = $state.snapshot(form.lines);
    const timer = setTimeout(async () => {
      try {
        totals = await api.previewTotals(lines);
        lineIssues = [];
      } catch (e) {
        lineIssues = (e as CommandError).issues;
      }
    }, PREVIEW_DELAY_MS);
    return () => clearTimeout(timer);
  });

  /** Draft: PNG pages of the saved draft. Issued: the e-mail text. */
  async function loadPreview(): Promise<void> {
    if (!detail) return;
    if (detail.invoice.status === "draft") {
      email = null;
      try {
        pages = await api.renderPreview(id);
        previewError = null;
      } catch (e) {
        pages = [];
        previewError = e as CommandError;
      }
    } else {
      pages = [];
      try {
        email = await api.emailText(id);
        previewError = null;
      } catch (e) {
        email = null;
        previewError = e as CommandError;
      }
      reminder = detail.overdue ? await api.reminderText(id).catch(() => null) : null;
    }
  }

  function touch(): void {
    dirty = true;
    confirming = null;
  }

  function lineError(index: number, field: string): boolean {
    return lineIssues.some((i) => i.line === index && i.field === `lines.${field}`);
  }

  async function run(action: () => Promise<void>, issue = false): Promise<void> {
    // One at a time: two saves could be stored in the wrong order.
    if (busy) return;
    busy = true;
    issuing = issue;
    try {
      await action();
      error = null;
    } catch (e) {
      error = e as CommandError;
    } finally {
      busy = false;
      const next = waiting;
      waiting = null;
      // Asks again if something is still unsaved.
      if (next) router.leave(next);
      else if (error) {
        // The box is above the form, the buttons are below it.
        await tick();
        errorBox?.focus();
      }
    }
  }

  /** Empty date and number inputs mean "use the default". */
  function normalized(f: DraftForm): DraftForm {
    return {
      ...f,
      issue_date: f.issue_date || null,
      taxable_supply_date: f.taxable_supply_date || null,
      due_days: typeof f.due_days === "number" && Number.isFinite(f.due_days) ? f.due_days : null,
    };
  }

  async function save(): Promise<void> {
    if (!form) return;
    const sent = $state.snapshot(form);
    await api.updateDraft(id, normalized(sent));
    await reload(sent);
    if (!dirty && confirming === "leave") confirming = null;
  }

  const onSave = () => run(save);

  const onIssue = () =>
    run(async () => {
      confirming = null;
      if (dirty) await save();
      if (dirty) {
        // Typed during the save: never issue without it, ask again.
        confirming = "issue";
        return;
      }
      sealed = true;
      try {
        await api.issueInvoice(id);
        refresh.bump();
        await reload();
      } finally {
        sealed = false;
      }
    }, true);

  const onDelete = () =>
    run(async () => {
      await api.deleteDraft(id);
      dirty = false;
      refresh.bump();
      router.go({ name: "invoices" });
    });

  // Copies the saved version, so unsaved changes are asked about first.
  const onDuplicate = () =>
    router.leave(() =>
      run(async () => {
        const copy = await api.duplicateInvoice(id);
        router.go({ name: "invoice", id: copy.id });
      }),
    );

  $effect(() =>
    router.guard((proceed) => {
      if (!dirty) return false;
      if (busy) {
        // A running save may leave nothing to ask about.
        waiting = proceed;
        return true;
      }
      leaving = proceed;
      confirming = "leave";
      tick().then(() => leaveButton?.focus());
      return true;
    }),
  );

  async function leave(keep: boolean): Promise<void> {
    if (keep) {
      // `run` goes there when the save is done and nothing is left unsaved.
      waiting = leaving;
      await run(save);
      if (dirty) {
        // Refused, or typed on meanwhile: stay here.
        confirming = null;
        await tick();
        errorBox?.focus();
      }
      return;
    }
    if (detail) {
      form = formFrom(detail);
      dirty = false;
    }
    confirming = null;
    leaving?.();
  }

  const onMarkPaid = () =>
    run(async () => {
      await api.markPaid(id, paidOn);
      refresh.bump();
      await reload();
    });

  const onOpenPdf = () => run(() => api.openInvoicePdf(id));

  const onMarkDelivered = () =>
    run(async () => {
      await api.markDelivered(id, deliveredOn);
      refresh.bump();
      await reload();
    });

  const onSaveAttachments = () =>
    run(async () => {
      const saved = await api.saveAttachments(id);
      notice = m.attachmentsSaved(saved.folder);
    });

  /** A cash-expenses line (hotové výdaje) to fill in by hand. */
  function addCashExpenses(): void {
    if (!form) return;
    const lang = form.language ?? "cs";
    form.lines.push({ ...blankLine(), description: m.cashExpensesLabel[lang] ?? "", unit: "" });
    touch();
  }

  function openTrip(): void {
    trip = { date: localToday(), route: "", purpose: "", km: "", approved_by: "", notes: "" };
    tripError = null;
  }

  /** Core prices the trip at the contact's rate; the editor adds the line
   *  and the report paragraph, which are saved with the draft. */
  async function addTrip(): Promise<void> {
    if (!form || !trip || form.contact_id === null) return;
    try {
      const expense = await api.tripExpense(
        form.contact_id,
        $state.snapshot(trip),
        form.language ?? "cs",
      );
      form.lines.push({
        ...blankLine(),
        description: expense.line_description,
        quantity: "1",
        unit: "",
        unit_price: minorToInput(expense.amount),
      });
      form.email_note = form.email_note.trim()
        ? `${form.email_note.trim()}\n\n${expense.email_block}`
        : expense.email_block;
      trip = null;
      tripError = null;
      touch();
    } catch (e) {
      tripError = e as CommandError;
      await tick();
      tripErrorBox?.focus();
    }
  }

  function pickContact(value: string): void {
    if (!form) return;
    const contactId = value === "" ? null : Number(value);
    form.contact_id = contactId;
    // The contact's invoice language is the default for its invoices.
    const contact = contacts.find((c) => c.id === contactId);
    if (contact) form.language = contact.language;
    // So are its due days, if it has any, as in core's `update_draft`.
    if (contact && contact.default_due_days !== null) form.due_days = contact.default_due_days;
    // And its rule for counting them from delivery.
    form.due_from_delivery = contact?.due_from_delivery ?? false;
    touch();
  }

  function onkeydown(event: KeyboardEvent): void {
    if (!isDraft || !(event.ctrlKey || event.metaKey)) return;
    if (event.key === "s") {
      event.preventDefault();
      onSave();
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!busy) confirming = "issue";
    }
  }
</script>

<svelte:window {onkeydown} />

<div class="editor">
  <div class="form-side">
    <div class="screen-header">
      <h1>
        {#if invoice?.number}{m.titleIssued(invoice.number)}{:else}{m.titleDraft}{/if}
      </h1>
      {#if invoice}
        <StatusLabel status={invoice.status} overdue={detail?.overdue ?? false} />
      {/if}
    </div>

    {#if invoice && detail?.payment_reversed}
      <p class="warning">
        {i18n.m.owed.reversedDetail(money(detail.outstanding, invoice.currency))}
      </p>
    {/if}

    {#if detail?.requests.some((r) => r.state === "pending")}
      <p class="warning">
        {m.pendingRequest}
        <button class="link" onclick={() => router.go({ name: "approvals" })}>
          {i18n.m.nav.approvals}
        </button>
      </p>
    {/if}

    <ErrorBox
      {error}
      title={issuing && error?.issues.length ? m.issueBlocked : undefined}
      bind:this={errorBox}
    />

    {#if detail}
      <div class="tags-row">
        <span class="tags-label">{i18n.m.tags.label}</span>
        {#if allTags.length > 0}
          <TagPicker
            tags={allTags}
            selected={detail.tags.map((t) => t.id)}
            label={i18n.m.tags.label}
            disabled={savingTags}
            max={MAX_TAGS}
            onchange={setTags}
          />
          {#if detail.tags.length >= MAX_TAGS}
            <span class="hint">{i18n.m.tags.limit(MAX_TAGS)}</span>
          {/if}
        {:else}
          <span class="muted">{i18n.m.tags.noneYet}</span>
        {/if}
        <button class="link" onclick={() => router.go({ name: "settings" })}>
          {i18n.m.tags.manage}
        </button>
      </div>
      <ErrorBox error={tagError} bind:this={tagErrorBox} />
    {/if}

    {#if invoice && form && isDraft}
      <div class="draft" inert={sealed}>
      <div class="form-grid">
        <label class="field wide">
          {m.customer}
          <select
            value={form.contact_id === null ? "" : String(form.contact_id)}
            onchange={(e) => pickContact(e.currentTarget.value)}
          >
            <option value="">{m.pickCustomer}</option>
            {#each contacts as c (c.id)}
              <option value={String(c.id)}>{c.name}{c.ico ? ` (${c.ico})` : ""}</option>
            {/each}
          </select>
        </label>
        <div class="wide">
          <button class="link" onclick={() => router.go({ name: "contacts", createNew: true })}>
            {m.newContact}
          </button>
        </div>
        <label class="field">
          {m.issueDate}
          <input type="date" bind:value={form.issue_date} oninput={touch} />
          <span class="hint">{m.issueDateHint}</span>
        </label>
        <label class="field">
          {m.supplyDate}
          <input type="date" bind:value={form.taxable_supply_date} oninput={touch} />
          <span class="hint">{m.supplyDateHint}</span>
        </label>
        <label class="field">
          {m.dueDays}
          <input
            class="number"
            type="number"
            min="0"
            max="365"
            bind:value={form.due_days}
            oninput={touch}
          />
        </label>
        <label class="field">
          {m.currency}
          <select bind:value={form.currency} onchange={touch}>
            <option value="CZK">CZK</option>
            {#if form.currency !== "CZK"}
              <!-- A draft from before: it cannot be issued, but must show
                   what it is until the user changes it. -->
              <option value={form.currency}>{form.currency}</option>
            {/if}
          </select>
        </label>
        <label class="field">
          {m.language}
          <select bind:value={form.language} onchange={touch}>
            <option value="cs">{i18n.m.language.cs}</option>
            <option value="en">{i18n.m.language.en}</option>
          </select>
        </label>
        <div class="field wide">
          <label class="check">
            <input
              type="checkbox"
              checked={form.due_from_delivery ?? false}
              onchange={(e) => {
                if (form) form.due_from_delivery = e.currentTarget.checked;
                touch();
              }}
            />
            {m.dueFromDelivery}
          </label>
          <span class="hint">{m.dueFromDeliveryHint}</span>
        </div>
      </div>

      <section>
        <h2>{m.lines}</h2>
        <table class="lines">
          <thead>
            <tr>
              <th>{m.description}</th>
              <th class="num">{m.quantity}</th>
              <th>{m.unit}</th>
              <th class="num">{m.unitPrice}</th>
              {#if detail?.charges_vat}<th class="num">{m.vatRate}</th>{/if}
              <th class="num">{m.lineTotal}</th>
              <th><span class="visually-hidden">{m.removeLine}</span></th>
            </tr>
          </thead>
          <tbody>
            {#each form.lines as line, i (i)}
              <tr>
                <td>
                  <input
                    class="desc"
                    aria-label={m.description}
                    bind:value={line.description}
                    oninput={touch}
                  />
                </td>
                <td>
                  <input
                    class="number qty"
                    aria-label={m.quantity}
                    aria-invalid={lineError(i, "quantity")}
                    bind:value={line.quantity}
                    oninput={touch}
                  />
                </td>
                <td>
                  <input class="unit" aria-label={m.unit} bind:value={line.unit} oninput={touch} />
                </td>
                <td>
                  <input
                    class="number price"
                    aria-label={m.unitPrice}
                    aria-invalid={lineError(i, "unit_price")}
                    bind:value={line.unit_price}
                    oninput={touch}
                  />
                </td>
                {#if detail?.charges_vat}
                  <td>
                    <input
                      class="number rate"
                      aria-label={m.vatRate}
                      aria-invalid={lineError(i, "vat_rate")}
                      bind:value={line.vat_rate}
                      oninput={touch}
                    />
                  </td>
                {/if}
                <td class="num">
                  {#if totals?.line_totals[i] !== undefined}
                    {money(totals.line_totals[i], currency)}
                  {/if}
                </td>
                <td>
                  <button
                    class="remove"
                    aria-label={m.removeLine}
                    title={m.removeLine}
                    onclick={() => {
                      form?.lines.splice(i, 1);
                      touch();
                    }}><Icon name="trash" size={16} /></button
                  >
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
        <div class="line-actions">
          <button
            onclick={() => {
              form?.lines.push(blankLine());
              touch();
            }}>{m.addLine}</button
          >
          <button onclick={addCashExpenses}>{m.addCashExpenses}</button>
          <button onclick={openTrip} disabled={trip !== null}>{m.tripOpen}</button>
        </div>
        {#if trip}
          <div class="trip" role="group" aria-label={m.tripTitle}>
            <h3>{m.tripTitle}</h3>
            {#if form.contact_id === null}
              <p class="warning">{m.tripNeedsContact}</p>
            {:else if formContact && formContact.mileage_rate === null}
              <p class="warning">{m.tripNoRate}</p>
            {:else if formContact?.mileage_rate}
              <p class="hint">{m.tripHint(money(formContact.mileage_rate, "CZK"))}</p>
            {/if}
            <ErrorBox error={tripError} bind:this={tripErrorBox} />
            <div class="form-grid">
              <label class="field">
                {m.tripDate}
                <input type="date" bind:value={trip.date} />
              </label>
              <label class="field">
                {m.tripKm}
                <input class="number" inputmode="decimal" bind:value={trip.km} />
              </label>
              <label class="field wide">
                {m.tripRoute}
                <input bind:value={trip.route} />
              </label>
              <label class="field wide">
                {m.tripPurpose}
                <input bind:value={trip.purpose} />
              </label>
              <label class="field">
                {m.tripApprovedBy}
                <input bind:value={trip.approved_by} />
              </label>
              <label class="field">
                {m.tripNotes}
                <input bind:value={trip.notes} />
              </label>
            </div>
            <div class="line-actions">
              <button
                class="primary"
                disabled={form.contact_id === null || formContact?.mileage_rate === null}
                onclick={addTrip}>{m.tripAdd}</button
              >
              <button onclick={() => (trip = null)}>{i18n.m.common.cancel}</button>
            </div>
          </div>
        {/if}
        {#if lineIssues.length > 0}
          <ul class="error-text small">
            {#each lineIssues as issue, i (i)}<li>{issueMessage(issue)}</li>{/each}
          </ul>
        {/if}
      </section>

      <label class="field">
        {m.note}
        <textarea rows="3" bind:value={form.note} oninput={touch}></textarea>
      </label>
      <label class="field">
        {m.emailNote}
        <textarea rows="4" bind:value={form.email_note} oninput={touch}></textarea>
        <span class="hint">{m.emailNoteHint}</span>
      </label>
      </div>
    {:else if invoice}
      <!-- Issued: everything as printed, read-only. -->
      <dl class="facts">
        <dt>{m.customer}</dt>
        <dd>{invoice.customer?.name ?? i18n.m.common.none}</dd>
        <dt>{m.issueDate}</dt>
        <dd>{date(invoice.issue_date)}</dd>
        <dt>{m.supplyDate}</dt>
        <dd>{date(invoice.taxable_supply_date)}</dd>
        <dt>{i18n.m.invoices.dueDate}</dt>
        <dd>{date(invoice.due_date)}</dd>
        {#if invoice.delivered_on}
          <dt>{m.deliveredOn}</dt>
          <dd>{date(invoice.delivered_on)}</dd>
        {/if}
        {#if detail?.payment_due && detail.payment_due !== invoice.due_date}
          <dt>{m.paymentDue}</dt>
          <dd>{date(detail.payment_due)} ({m.paymentDueNote(invoice.due_days)})</dd>
        {/if}
        <dt>{m.variableSymbol}</dt>
        <dd class="mono">{invoice.variable_symbol ?? i18n.m.common.none}</dd>
        <dt>{m.issuedAt}</dt>
        <dd>{timestamp(invoice.issued_at)}</dd>
        {#if invoice.paid_at}
          <dt>{m.paidAt}</dt>
          <dd>{date(invoice.paid_at)}</dd>
        {/if}
        <dt>{m.createdBy}</dt>
        <dd>{i18n.m.actor[invoice.created_by]}</dd>
      </dl>
      <table>
        <thead>
          <tr>
            <th>{m.description}</th>
            <th class="num">{m.quantity}</th>
            <th>{m.unit}</th>
            <th class="num">{m.unitPrice}</th>
            <th class="num">{m.lineTotal}</th>
          </tr>
        </thead>
        <tbody>
          {#each invoice.lines as line (line.position)}
            <tr>
              <td>{line.description}</td>
              <td class="num">{decimalToInput(line.quantity)}</td>
              <td>{line.unit}</td>
              <td class="num">{money(line.unit_price, invoice.currency)}</td>
              <td class="num">{money(line.total, invoice.currency)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#if invoice.note}<p>{invoice.note}</p>{/if}
      {#if invoice.email_note}
        <div>
          <h3>{m.emailNote}</h3>
          <p class="pre">{invoice.email_note}</p>
        </div>
      {/if}
    {/if}

    {#if invoice}
      {@const t = isDraft ? totals?.totals.stored : invoice.totals}
      {#if t}
        <table class="totals">
          <tbody>
            {#if detail?.charges_vat}
              <tr><td>{m.base}</td><td class="num">{money(t.base, currency)}</td></tr>
              <tr><td>{m.vat}</td><td class="num">{money(t.vat, currency)}</td></tr>
            {/if}
            <tr class="grand">
              <td>{m.total}</td>
              <td class="num">{money(t.total, currency)}</td>
            </tr>
            {#if detail && detail.outstanding > 0 && (detail.received > 0 || detail.payment_reversed)}
              <tr>
                <td>{i18n.m.owed.received}</td>
                <td class="num">{money(detail.received, currency)}</td>
              </tr>
              <tr>
                <td>{i18n.m.owed.rest}</td>
                <td class="num">{money(detail.outstanding, currency)}</td>
              </tr>
            {/if}
          </tbody>
        </table>
      {/if}

      {#if !isDraft}
        <ErrorBox error={paymentsError} />
        {#if payments && payments.linked.length > 0}
          <section class="card">
            <h2>{i18n.m.payments.linked}</h2>
            {#each payments.linked as movement (movement.id)}
              <MovementInfo {movement} />
              {#if movement.reversed}
                <p class="warning">{i18n.m.payments.reversedHere}</p>
              {/if}
            {/each}
          </section>
        {/if}
        {#if payments}
          <PaymentSuggestions
            title={i18n.m.payments.suggestedHere}
            suggestions={payments.suggestions}
            currentInvoice={id}
            onchanged={async () => {
              await load();
              refresh.bump();
            }}
          />
        {/if}
      {/if}

      {#if notice}<p class="muted" role="status">{notice}</p>{/if}
      <div class="actions">
        {#if isDraft}
          {#if confirming === "issue"}
            <p class="confirm">{m.issueConfirm}</p>
            <button class="primary" disabled={busy} onclick={onIssue}>{m.issue}</button>
            <button onclick={() => (confirming = null)}>{i18n.m.common.cancel}</button>
          {:else if confirming === "delete"}
            <p class="confirm">{m.deleteConfirm}</p>
            <button class="danger" disabled={busy} onclick={onDelete}>{m.delete}</button>
            <button onclick={() => (confirming = null)}>{i18n.m.common.cancel}</button>
          {:else if confirming === "leave"}
            <p class="confirm" role="alert">{m.leaveConfirm}</p>
            <button class="primary" disabled={busy} onclick={() => leave(true)} bind:this={leaveButton}>
              {m.leaveSave}
            </button>
            <button class="danger" disabled={busy} onclick={() => leave(false)}>{m.leaveDiscard}</button>
            <button onclick={() => (confirming = null)}>{i18n.m.common.cancel}</button>
          {:else}
            <button class="primary" disabled={busy} onclick={() => (confirming = "issue")}>
              {m.issue}
            </button>
            <button disabled={busy || !dirty} onclick={onSave}>{m.save}</button>
            {#if dirty}<span class="muted small">{m.unsaved}</span>{/if}
            <span class="spacer"></span>
            <button onclick={onDuplicate} disabled={busy}>{m.duplicate}</button>
            <button class="danger" onclick={() => (confirming = "delete")} disabled={busy}>
              {m.delete}
            </button>
          {/if}
        {:else}
          <button onclick={onOpenPdf} disabled={busy}>{m.openPdf}</button>
          <button onclick={onSaveAttachments} disabled={busy}>{m.saveAttachments}</button>
          <button onclick={onDuplicate} disabled={busy}>{m.duplicate}</button>
          {#if invoice.status !== "cancelled"}
            <label class="field">
              {m.deliveredOn}
              <input
                type="date"
                bind:value={deliveredOn}
                max={localToday()}
                title={m.deliveredHint}
              />
            </label>
            <button disabled={busy || !deliveredOn} onclick={onMarkDelivered}>
              {m.markDelivered}
            </button>
          {/if}
          {#if invoice.status === "issued" || invoice.status === "partially_paid"}
            <span class="spacer"></span>
            <label class="field">
              {m.paidOn}
              <input
                type="date"
                bind:value={paidOn}
                max={localToday()}
                aria-describedby="paid-on-hint"
              />
            </label>
            <button disabled={busy || !paidOn} onclick={onMarkPaid}>{m.markPaid}</button>
            <p id="paid-on-hint" class="hint paid-hint">{m.paidOnHint}</p>
          {/if}
        {/if}
      </div>
    {/if}
  </div>

  <aside class="preview" aria-label={m.preview}>
    {#if previewError}
      <ErrorBox error={previewError} />
    {/if}
    {#if isDraft}
      <p class="hint">{dirty ? m.previewStale : m.previewNote}</p>
      {#each pages as page, i (i)}
        <img src={page} alt="{m.preview} {i + 1}" />
      {/each}
    {:else if email}
      {#if reminder}
        <section>
          <h2>{m.reminderText}</h2>
          <label class="field">
            {m.emailSubject}
            <input readonly value={reminder.subject} onfocus={(e) => e.currentTarget.select()} />
          </label>
          <label class="field">
            {m.emailBody}
            <textarea
              readonly
              rows="12"
              value={reminder.body}
              onfocus={(e) => e.currentTarget.select()}
            ></textarea>
          </label>
          <p class="hint">{m.reminderHint}</p>
        </section>
      {/if}
      <section>
        <h2>{m.emailText}</h2>
        <label class="field">
          {m.emailSubject}
          <input readonly value={email.subject} onfocus={(e) => e.currentTarget.select()} />
        </label>
        <label class="field">
          {m.emailBody}
          <textarea
            readonly
            rows="14"
            value={email.body}
            onfocus={(e) => e.currentTarget.select()}
          ></textarea>
        </label>
        <p class="hint">{m.emailHint}</p>
      </section>
    {/if}
  </aside>
</div>

<style>
  .tags-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
  }
  /* The same size as the chips beside it. */
  .tags-row .link {
    font-size: var(--size-small);
  }
  .tags-label {
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .editor {
    display: grid;
    grid-template-columns: minmax(600px, 3fr) minmax(320px, 2fr);
    min-height: 100%;
  }
  .form-side {
    padding: var(--space-8) var(--space-10);
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    min-width: 0;
  }
  /* Only carries `inert`: its children stay items of `.form-side`. */
  .draft {
    display: contents;
  }
  .preview {
    border-left: 1px solid var(--border);
    background: var(--sidebar);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    min-width: 0;
  }
  .preview img {
    width: 100%;
    height: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--paper);
  }
  .lines td,
  .lines th {
    padding: var(--space-1);
  }
  .lines input {
    padding: 0 var(--space-2);
  }
  .lines td:first-child,
  .lines th:first-child {
    padding-left: var(--space-3);
  }
  .lines input {
    width: 100%;
  }
  .lines td:first-child {
    width: 100%;
  }
  .lines td:last-child,
  .lines th:last-child {
    padding-right: var(--space-3);
  }
  /* An icon, so the row keeps room for the description in the narrow
     column next to the preview. */
  .lines .remove {
    width: var(--control-height);
    padding: 0;
    border-color: transparent;
    background: none;
    color: var(--text-muted);
  }
  .lines .remove:hover:not(:disabled) {
    color: var(--negative);
    background: var(--negative-subtle);
  }
  .lines .desc {
    min-width: 120px;
  }
  .lines .qty,
  .lines .rate {
    width: 64px;
  }
  .lines .unit {
    width: 56px;
  }
  .lines .price {
    width: 100px;
  }
  .totals {
    width: auto;
    min-width: 320px;
    align-self: flex-end;
  }
  /* The amount due stands on the ink rule, as on the printed invoice. */
  .totals .grand td {
    font-weight: var(--weight-bold);
    font-size: var(--size-title);
    border-top: 2px solid var(--text);
    border-bottom: 0;
  }
  .actions {
    display: flex;
    align-items: flex-end;
    gap: var(--space-3);
    flex-wrap: wrap;
  }
  .spacer {
    flex: 1;
  }
  .confirm {
    width: 100%;
  }
  .paid-hint {
    width: 100%;
    margin: 0;
    text-align: right;
  }
  .warning {
    color: var(--warning);
  }
  .line-actions {
    display: flex;
    gap: var(--space-3);
    flex-wrap: wrap;
  }
  .trip {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .trip h3 {
    margin: 0;
  }
  .pre {
    white-space: pre-wrap;
  }
  .facts {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-6);
    margin: 0;
  }
  .facts dt {
    color: var(--text-muted);
  }
  .facts dd {
    margin: 0;
  }
  ul {
    margin: 0;
    padding-left: var(--space-4);
  }
</style>
