import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PageErrorBoundary } from "./PageErrorBoundary";

function ThrowingPage(): never {
  throw new Error("render failed");
}

const labels = {
  title: "Page unavailable",
  detail: "The page could not be displayed.",
  backLabel: "Back to tunnels",
  retryLabel: "Retry",
};

describe("PageErrorBoundary", () => {
  let consoleError: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined);
  });

  afterEach(() => {
    cleanup();
    consoleError.mockRestore();
  });

  it("contains a render error and offers a back action", () => {
    const onBack = vi.fn();

    render(
      <PageErrorBoundary resetKey="logs" onBack={onBack} {...labels}>
        <ThrowingPage />
      </PageErrorBoundary>,
    );

    expect(screen.getByRole("heading", { name: labels.title })).toBeVisible();
    expect(screen.getByText(labels.detail)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: labels.backLabel }));
    expect(onBack).toHaveBeenCalledOnce();
  });

  it("resets when the active page changes", () => {
    const onBack = vi.fn();
    const { rerender } = render(
      <PageErrorBoundary resetKey="logs" onBack={onBack} {...labels}>
        <ThrowingPage />
      </PageErrorBoundary>,
    );

    rerender(
      <PageErrorBoundary resetKey="tunnels" onBack={onBack} {...labels}>
        <div>Healthy tunnels page</div>
      </PageErrorBoundary>,
    );

    expect(screen.getByText("Healthy tunnels page")).toBeVisible();
    expect(screen.queryByRole("heading", { name: labels.title })).toBeNull();
  });

  it("retries the current page without reloading the application", () => {
    let shouldThrow = true;
    function RetryPage() {
      if (shouldThrow) throw new Error("temporary render failure");
      return <div>Recovered page</div>;
    }

    render(
      <PageErrorBoundary resetKey="logs" onBack={vi.fn()} {...labels}>
        <RetryPage />
      </PageErrorBoundary>,
    );

    shouldThrow = false;
    fireEvent.click(screen.getByRole("button", { name: labels.retryLabel }));
    expect(screen.getByText("Recovered page")).toBeVisible();
  });
});
