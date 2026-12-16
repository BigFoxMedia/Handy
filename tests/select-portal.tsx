import React from "react";
import { createRoot } from "react-dom/client";
import "../src/App.css";
import { Dialog } from "../src/components/ui/Dialog";
import { Select } from "../src/components/ui/Select";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");

createRoot(root).render(
  <Dialog open onOpenChange={() => {}} title="Re-transcribe" closeLabel="Close">
    <div style={{ padding: 16 }}>
      <Select
        value="auto"
        options={[
          { value: "auto", label: "Auto" },
          { value: "en", label: "English" },
          { value: "he", label: "Hebrew" },
        ]}
        onChange={() => {}}
        isClearable={false}
      />
    </div>
  </Dialog>,
);
