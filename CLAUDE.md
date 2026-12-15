# CLAUDE.md

Leia `docs/PLAN.md` inteiro antes de qualquer coisa. Ele é a fonte de verdade das decisões,
da arquitetura e do status. Atualize o status dele ao fim de cada marco.

## Como trabalhar neste projeto

- O dono está **aprendendo** programação gráfica e de MMO enquanto constrói. Cada conceito novo
  deve ser explicado quando aparecer (o que é, por que existe, onde está no código), em português.
- Avance em marcos pequenos que terminam em algo visível. Não adiante etapas do plano sem combinar.
- Não adicione dependências novas sem discutir antes e registrar a decisão em `docs/PLAN.md`.
- Respeite as fronteiras entre crates (seção "Arquitetura" do plano). `protocol`, `sim`, `world`
  e `server` nunca dependem do renderer.

## Limites do ambiente do agente

- Se você tem um shell **no Mac do dono** (por exemplo, rodando no Claude Code dentro desta pasta),
  rode `cargo check`, `cargo test` e `cargo run -p rol-client` você mesmo e corrija os erros em ciclo.
  Antes de mudar código, rode `cargo test` para saber o estado de partida.
- Se você roda numa VM Linux sem Rust e sem GPU (por exemplo, no chat do Claude), **não consegue compilar
  nem rodar o jogo**: escreva o código com cuidado e peça a saída de `cargo check`/`cargo test` ao dono.
- Antes de escrever código de `wgpu` ou `winit`, leia o exemplo oficial **da versão fixada**
  (a API do wgpu muda muito entre versões; tutoriais antigos estão errados para a 31):
  - exemplos: `https://raw.githubusercontent.com/gfx-rs/wgpu/v<versão>/examples/features/src/...`
  - código dos crates: `https://static.crates.io/crates/<nome>/<nome>-<versão>.crate`
  - versões: `https://index.crates.io/...` (o índice do crates.io é acessível; rustup não é)
- `git commit` e `git push`: só quando o dono pedir. Se estiver numa VM com a pasta montada, deixe o commit
  para o dono (evita arquivos `.lock` presos).
- Repositório no GitHub via SSH (`git@github.com:daviarimateia93/rol-v2.git`), branch `main`.
  Nunca reescreva histórico já enviado (sem `--amend`, `rebase` ou `push --force` em commits publicados).
- Antes de commitar: `cargo fmt --check`, `cargo clippy --all-targets` sem avisos e `cargo test` passando.
- Mac do dono: Apple Silicon, rustup via Homebrew (keg-only), PATH em `~/.zprofile`,
  rustc/cargo 1.100.1.

## Testes automatizados

Todo código novo de regra, protocolo ou mundo vem com teste (`cargo test`). Veja a estratégia em
`docs/PLAN.md`, seção "Testes automatizados". Resumo: `sim`, `world`, `protocol` e `server` são testados
sem GPU; todo shader novo ganha um teste de validação com `naga`; passo de tempo fixo e semente nos
sorteios para manter a simulação determinística.

## Projeto de referência

`~/Dev/Repositories/roseonline-like` (Java, JMonkeyEngine, assets do ROSE Online). É só **referência
de design**: regras de combate, skills, estrutura de servidor, lições do que deu errado.
Não copie código nem assets de lá (os assets do ROSE têm direitos autorais e o jogo novo precisa de
conteúdo original). Veja a seção "Lições do roseonline-like" do plano.
