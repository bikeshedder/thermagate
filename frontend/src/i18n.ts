import { createI18n, type CatalogFiles } from "@kiesel-ui/kiesel";

export const i18n = createI18n({
  languages: [
    // 24-hour clock, weeks from Monday and ISO dates in English: the heat pumps are European
    { code: "en", label: "English", formats: { timeFormat: "24h", weekStart: 1, datePattern: "YYYY-MM-DD" } },
    { code: "de", label: "Deutsch", formats: { timeFormat: "24h", weekStart: 1 } },
  ],
  catalogs: {
    ...import.meta.glob("./locales/en/*.json", { eager: true }),
    ...import.meta.glob(["./locales/*/*.json", "!./locales/en/*.json"]),
  } as CatalogFiles,
});

export const { t, language, setLanguage } = i18n;
