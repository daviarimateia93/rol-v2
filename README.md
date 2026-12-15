# rol-v2

MMORPG de mundo contínuo, escrito em Rust sobre `wgpu`, com base própria (sem engine pronta).
Servidor autoritativo, protocolo compartilhado e cliente com renderer feito à mão.

## Como rodar

```bash
cargo check          # compila tudo
cargo test           # testes (sem GPU): shaders, câmera, malha, layout dos uniforms
cargo run -p rol-client
```

Você deve ver um chão verde com um cubo vermelho girando, um bloco laranja meio enterrado no chão
e um pilar cinza, iluminados por um sol.

Controles: arrastar com o botão esquerdo orbita a câmera; scroll (roda ou trackpad) aproxima e afasta.
Logs: `RUST_LOG=debug cargo run -p rol-client`.

## Estrutura

| Crate | Papel |
|---|---|
| `crates/protocol` | Mensagens cliente/servidor. Sem rede, sem render, sem regras. |
| `crates/client` | Janela (`winit`) e renderer (`wgpu`). Shaders WGSL em `crates/client/shaders`. |

Previstos: `sim` (regras compartilhadas), `server`, `world` (células e streaming), `assets` (cooker), `editor`.

Regra de dependência: `protocol`, `sim`, `world` e `server` nunca dependem do renderer.
Assim o crate de render pode ser trocado (por exemplo por Bevy) sem refazer o resto.

## Decisões tomadas

- Linguagem: Rust, cliente e servidor. Renderer próprio sobre `wgpu` (Metal no Mac, Vulkan/DX12 no Windows).
- Mundo contínuo dentro de cada região, em células; dungeons e interiores são espaços instanciados com loading.
- Servidor autoritativo, AoI por células, movimento enviado como intenção (não posição).
- Itens e mapa como dados (tabela de itens, células exportadas para o servidor), nunca código gerado.
- Editor dentro do próprio cliente (`egui`), mais adiante.
- Performance desde o início: cena de estresse (200 personagens, 50 magias, zoom máximo e mínimo) e orçamento por frame.

## Roadmap

MMORPG com a jogabilidade do ROSE Online num mundo como o de Breath of the Wild, com LOD no espírito
da Unreal. Detalhes, decisões e status em [`docs/PLAN.md`](docs/PLAN.md).

1. Fundamentos do renderer (marcos 1 a 6, atual: 3), terminando com um personagem andando no terreno
2. Mundo grande: streaming, LOD do terreno, céu e névoa, cooker, HLOD, sombras (marcos 7 a 11)
3. MMO mínimo: rede, movimento autoritativo, combate (marcos 12 a 14)
4. Cara de jogo: personagem animado, efeitos, skills e itens (marcos 15 a 17)
5. Conteúdo e mundo de MMO: editor, dungeons, persistência, sistemas do ROSE, segunda região (marcos 18 a 22)

## Versões fixadas

`wgpu 31`, `winit 0.30`, `glam 0.34`. A API do wgpu muda entre versões maiores: confira o exemplo oficial
da versão antes de copiar código de tutoriais.
# rol-v2
