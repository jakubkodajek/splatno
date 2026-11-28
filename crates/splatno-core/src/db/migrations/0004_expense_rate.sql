-- Flat-rate expense category (výdajový paušál, § 7 odst. 7 of the income tax
-- act 586/1992 Sb.) of the invoiced income, in percent. The dashboard uses it
-- for the flat-tax band limits (§ 2a). 60 % covers trades such as IT services.
ALTER TABLE profile
    ADD COLUMN expense_rate TEXT NOT NULL DEFAULT '60'
    CHECK (expense_rate IN ('80', '60', '40', '30'));
