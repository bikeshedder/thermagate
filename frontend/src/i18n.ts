import { createI18n, type CatalogFiles } from "@kiesel-ui/kiesel";

export const i18n = createI18n({
  languages: [
    { code: "en", label: "English" },
    { code: "de", label: "Deutsch" },
  ],
  catalogs: {
    ...import.meta.glob("./locales/en/*.json", { eager: true }),
    ...import.meta.glob(["./locales/*/*.json", "!./locales/en/*.json"]),
  } as CatalogFiles,
});

export const { t, language, setLanguage } = i18n;
