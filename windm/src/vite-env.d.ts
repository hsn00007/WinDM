/// <reference types="vite/client" />

// React 19 moved JSX under React (motion branch, for @animate-ui/react); keep the short name WinDM uses.
import type { JSX as ReactJSX } from "react";
declare global {
  namespace JSX {
    type Element = ReactJSX.Element;
  }
}
