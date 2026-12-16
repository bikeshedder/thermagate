import { render } from "@solidjs/web";
import "@kiesel-ui/kiesel/styles/global.css";
import { I18nProvider, ToastProvider } from "@kiesel-ui/kiesel";
import { App } from "./App";
import { i18n } from "./i18n";
import { Router } from "./router";

await i18n.ready();
render(
  () => (
    <I18nProvider i18n={i18n}>
      <ToastProvider>
        <Router>{(props) => <App>{props.children}</App>}</Router>
      </ToastProvider>
    </I18nProvider>
  ),
  document.getElementById("root")!,
);
