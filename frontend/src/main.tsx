import { createRoot } from "react-dom/client";
import Annotator from "./Annotator";
import App from "./App";
import "./styles.css";

const annotate = /^#annotate=(\d+)/.exec(window.location.hash);

createRoot(document.getElementById("root")!).render(annotate ? <Annotator id={Number(annotate[1])} /> : <App />);
