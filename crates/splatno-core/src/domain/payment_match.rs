//! Which invoice an incoming payment belongs to: the vocabulary of the
//! matching rules.

text_enum! {
    /// How well a movement fits an invoice, best first.
    pub enum MatchKind {
        /// Variable symbol, amount and currency agree and nothing competes.
        Exact => "exact",
        /// They agree, but not unambiguously; see [`CheckReason`].
        Check => "check",
        /// Only the variable symbol agrees.
        VsOnly => "vs_only",
        /// No usable variable symbol; only amount and currency agree.
        AmountOnly => "amount_only",
        /// Fits an invoice that was marked paid by hand. Confirming only
        /// links the two.
        AlreadyPaid => "already_paid",
        /// No rule suggests the pair; the user chose it.
        Manual => "manual",
    }
}

text_enum! {
    /// Why a full agreement is [`MatchKind::Check`] and not
    /// [`MatchKind::Exact`].
    pub enum CheckReason {
        /// Several open invoices fit the movement.
        SeveralInvoices => "several_invoices",
        /// Several movements fit the invoice.
        SeveralMovements => "several_movements",
        /// The money came before the invoice was issued.
        BeforeIssue => "before_issue",
    }
}
