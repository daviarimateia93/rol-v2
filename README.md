# rol-v2

MMORPG com a jogabilidade do ROSE Online num mundo como o de Breath of the Wild, escrito em Rust
sobre `wgpu`, com base própria (sem engine pronta). Desenvolvimento solo, aprendendo enquanto constrói.

Pilares:
- **mundo grande e contínuo**, com o horizonte visível; dungeons e interiores são mapas avulsos com loading;
- **LOD eficiente** no espírito da Unreal: células com streaming, LOD gerado offline, HLOD, culling na GPU;
- **jogabilidade estilo ROSE** com servidor autoritativo: clicar para andar, chase camera, skills, itens.

Estado atual: marco 2 de 22 concluído (malha com câmera, depth e luz). Plano completo, decisões e status
em [`docs/PLAN.md`](docs/PLAN.md).

## Como rodar

Requisitos: Rust estável (a versão é fixada por `rust-toolchain.toml`) e uma GPU com Metal, Vulkan ou DX12.

```bash
git clone git@github.com:daviarimateia93/rol-v2.git
cd rol-v2
cargo test               # testes sem GPU: shaders, câmera, malha, layout dos uniforms
cargo run -p rol-client  # abre o cliente
```

Você deve ver um chão verde com um cubo vermelho girando, um bloco laranja meio enterrado no chão
e um pilar cinza, iluminados por um sol.

- Arrastar com o botão esquerdo: orbita a câmera.
- Scroll (roda ou trackpad): aproxima e afasta.
- Logs detalhados: `RUST_LOG=debug cargo run -p rol-client`.

## Estrutura

| Caminho | Papel |
|---|---|
| `crates/protocol` | Mensagens cliente/servidor. Sem rede, sem render, sem regras. |
| `crates/client` | Janela (`winit`), renderer (`wgpu`), câmera e input. Shaders WGSL em `crates/client/shaders`. |
| `docs/PLAN.md` | Visão, decisões, arquitetura, roadmap e questões em aberto. Fonte de verdade do projeto. |
| `docs/vertice-matriz.html` | Página interativa de estudo: como uma matriz transforma um vértice. |
| `docs/history/` | Versões anteriores do plano. |
| `CLAUDE.md` | Instruções para agentes de IA que trabalham no projeto. |

Previstos: `world` (mapa, células, alturas), `sim` (regras compartilhadas), `assets` (cooker),
`server`, `editor`.

Regra de dependência: `protocol`, `sim`, `world`, `assets` e `server` nunca dependem do renderer.
Assim o crate de render pode ser trocado (por exemplo por Bevy) sem refazer o resto.

## Roadmap

1. Fundamentos do renderer (marcos 1 a 6, atual: 3), terminando com um personagem andando no terreno
2. Mundo grande: streaming, LOD do terreno, céu e névoa, cooker, HLOD, sombras (marcos 7 a 11)
3. MMO mínimo: rede, movimento autoritativo, combate (marcos 12 a 14)
4. Cara de jogo: personagem animado, efeitos, skills e itens (marcos 15 a 17)
5. Conteúdo e mundo de MMO: editor, dungeons, persistência, sistemas do ROSE, segunda região (marcos 18 a 22)

## Versões fixadas

`wgpu 31`, `winit 0.30`, `glam 0.34`. A API do wgpu muda entre versões maiores: confira o exemplo oficial
da versão antes de copiar código de tutoriais.
