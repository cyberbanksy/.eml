# frozen_string_literal: true

class Doteml < Formula
  desc "Convert .eml email files to PDF, PNG, JPG, or HTML"
  homepage "https://github.com/cyberbanksy/.eml"
  version "0.2.6"
  if OS.mac?
    if Hardware::CPU.arm?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.6/doteml-aarch64-apple-darwin.tar.xz"
      sha256 "2b725dfc640c20f15883f758786984369a43cfd63f396ee089fa90f8ebfd16b0"
    end
    if Hardware::CPU.intel?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.6/doteml-x86_64-apple-darwin.tar.xz"
      sha256 "80225aca6342ed6022ed612cf3bb907e00dcd1126c26705ae05fb138108ef66b"
    end
  end
  if OS.linux?
    if Hardware::CPU.arm?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.6/doteml-aarch64-unknown-linux-gnu.tar.xz"
      sha256 "5c2ff0007cf3019ec2d451c7a7e208a0df8d83b83f2b97116e08fa588845c8e0"
    end
    if Hardware::CPU.intel?
      url "https://github.com/cyberbanksy/.eml/releases/download/v0.2.6/doteml-x86_64-unknown-linux-gnu.tar.xz"
      sha256 "1a43606cfd52060fea64b9273f1d5b67f39637740f11bd37f2da83a3b55b863c"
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
