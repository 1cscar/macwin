import { createRoot } from "react-dom/client";
import Annotator from "./Annotator";
import App from "./App";
import CaptureBar from "./CaptureBar";
import RecBar from "./RecBar";
import "./styles.css";

const hash = window.location.hash;
const annotate = /^#annotate=(\d+)/.exec(hash);

const view = annotate ? (
  <Annotator id={Number(annotate[1])} />
) : hash === "#capturebar" ? (
  <CaptureBar />
) : hash === "#recbar" ? (
  <RecBar />
) : (
  <App />
);

createRoot(document.getElementById("root")!).render(view);
