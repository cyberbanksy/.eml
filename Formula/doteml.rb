# frozen_string_literal: true

class Doteml < Formula
  desc "Convert .eml and Outlook .msg email files to PDF, PNG, JPG, or HTML"
  homepage "https://github.com/cyberbanksy/.eml"
  version "0.2.10"
  if OS.mac?
    if Hardware::CPU.arm?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.10/doteml-aarch64-apple-darwin.tar.xz"
      sha256 "164d4b9067df9a929836b823157813a25e3aaa49bb7fa8d93b9525652bd0cc95"
    end
    if Hardware::CPU.intel?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.10/doteml-x86_64-apple-darwin.tar.xz"
      sha256 "b5f476cc48754e598166bb821bb1395f8d51b1d12e009d73c83b4629c9d518d2"
    end
  end
  if OS.linux?
    if Hardware::CPU.arm?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.10/doteml-aarch64-unknown-linux-gnu.tar.xz"
      sha256 "41a9af7ec901d6816e5ef1deda8a45a75a4f36efa7df8f04aecbad2a77b01c53"
    end
    if Hardware::CPU.intel?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.10/doteml-x86_64-unknown-linux-gnu.tar.xz"
      sha256 "547886819c2640c56fd279e76e990b6ee5c43cf9e06ef5eccdb5bcc4ef604424"
    end
  end
  license "MIT"

  BINARY_ALIASES = {
    "aarch64-apple-darwin":      {},
    "aarch64-unknown-linux-gnu": {},
    "x86_64-apple-darwin":       {},
    "x86_64-pc-windows-gnu":     {},
    "x86_64-unknown-linux-gnu":  {},
  }.freeze

  def target_triple
    cpu = Hardware::CPU.arm? ? "aarch64" : "x86_64"
    os = OS.mac? ? "apple-darwin" : "unknown-linux-gnu"

    "#{cpu}-#{os}"
  end

  def install_binary_aliases!
    BINARY_ALIASES[target_triple.to_sym].each do |source, dests|
      dests.each do |dest|
        bin.install_symlink bin/source.to_s => dest
      end
    end
  end

  def install
    if OS.mac? && Hardware::CPU.arm?
      bin.install "doteml", "eml2html", "eml2jpg", "eml2pdf", "eml2png"
    end
    if OS.mac? && Hardware::CPU.intel?
      bin.install "doteml", "eml2html", "eml2jpg", "eml2pdf", "eml2png"
    end
    if OS.linux? && Hardware::CPU.arm?
      bin.install "doteml", "eml2html", "eml2jpg", "eml2pdf", "eml2png"
    end
    if OS.linux? && Hardware::CPU.intel?
      bin.install "doteml", "eml2html", "eml2jpg", "eml2pdf", "eml2png"
    end

    install_binary_aliases!

    # Homebrew will automatically install these, so we don't need to do that
    doc_files = Dir["README.*", "readme.*", "LICENSE", "LICENSE.*", "CHANGELOG.*"]
    leftover_contents = Dir["*"] - doc_files

    # Install any leftover files in pkgshare; these are probably config or
    # sample files.
    pkgshare.install(*leftover_contents) unless leftover_contents.empty?
  end
end
