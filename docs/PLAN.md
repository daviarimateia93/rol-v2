# rol-v2: plano e decisões

Última atualização: 2026-12-15 (revisão geral do plano; a versão anterior está em
`docs/history/PLAN-2026-12-09.md`). Status atual: **marco 2 concluído** (cubos com câmera orbital,
depth e luz simples). Próximo: **marco 3** (ferramentas de base do renderer).

## 1. Visão

Um **MMORPG com a jogabilidade do ROSE Online num mundo como o de Breath of the Wild**, feito sozinho,
sobre uma base própria em Rust que cresce junto com o jogo (como o Minecraft nasceu), não uma engine
genérica. Aprender construindo é parte do objetivo.

Três pilares, nesta ordem de risco técnico:

1. **Mundo como o de BotW.** Grande, contínuo, sem loading ao andar, com o horizonte visível
   (montanhas distantes, névoa atmosférica), visual estilizado. O mapa pode ser alterado e melhorado
   depois.
2. **LOD eficiente, no espírito da Unreal.** Grade de células com streaming automático por distância
   (como o *World Partition*), versões simplificadas geradas offline para longe (LOD de malha e
   *HLOD* por célula), culling na GPU e orçamento medido. É o que permite o pilar 1 rodar a 60 fps.
3. **Jogabilidade de MMORPG estilo ROSE.** Clicar no chão para andar, câmera que segue o personagem,
   alvo por clique, auto-ataque, skills com efeitos, itens com refino e gemas, classes, party, NPCs e
   lojas. Servidor autoritativo.

**Dungeons, interiores e cidades fechadas são mapas avulsos**: arquivos de mapa próprios, pequenos,
carregados inteiros atrás de uma tela de loading, ligados ao mundo por portais.

### Metas mensuráveis (a validar com a cena de estresse)

| Meta | Valor inicial | Por que esse valor |
|---|---|---|
| Tamanho de uma região contínua | 8 × 8 km (64 km²) | ordem de grandeza do mapa de BotW (estimado em torno de 70 km²) |
| Distância de visão | terreno até o limite da região, com névoa; objetos com detalhe até ~500 m, HLOD até ~3 km | o horizonte de BotW é o que vende o tamanho |
| Desempenho | 60 fps (16,6 ms por frame) na máquina mais fraca do dono | |
| Cena de estresse | 200 personagens, 50 magias simultâneas, zoom máximo e mínimo, câmera parada no ponto mais denso do mapa | rodada toda semana |
| Jogadores por região | 300 a 500 (bots de carga) | define o orçamento do servidor e da AoI |

## 2. Decisões e motivos

### Base técnica

| Decisão | Motivo |
|---|---|
| Rust no cliente e no servidor | desempenho previsível, sem GC no loop; crates compartilhados |
| Renderer próprio sobre `wgpu` (`winit` para janela) | Metal nativo no Mac, Vulkan/DX12 no Windows; controle total; o dono quer aprender |
| Não usar engine pronta (Unity, Unreal, Godot) | o objetivo é a base própria; Rust não é primeira classe nelas |
| Bevy como plano B do cliente | renderer genérico e API instável; ainda assim é a saída se o renderer próprio travar (gatilho na seção 5) |
| `glam 0.34` para matemática | padrão do ecossistema (Bevy, exemplos do wgpu), SIMD, testado (decidido no marco 2) |
| `bytemuck` (com `derive`) para mandar structs à GPU | `&[Vertex]` vira bytes sem cópia e sem `unsafe`; já vinha com o wgpu |
| `naga 31` como dev-dependency | valida os shaders WGSL em `cargo test` com o mesmo compilador do wgpu |
| Dependências novas só depois de discutidas e registradas aqui | regra do `CLAUDE.md` |

### Mundo e LOD

| Decisão | Motivo |
|---|---|
| Mundo contínuo **dentro de cada região**; regiões ligadas por transição | continuidade entre processos de servidor é a parte mais difícil; fica para depois |
| Coordenadas destras, +Y para cima, 1 unidade = 1 metro, `f32` local à região | mesma convenção do glTF (assets sem conversão de eixo, lição do roseonline-like); numa região de 8 km o `f32` ainda tem ~1 mm de precisão |
| **Render relativo à câmera** e **reversed-Z** | sem isso, objetos longe da origem tremem e o depth perde precisão ao longe (hoje 10 m já ocupam 99% da faixa de depth); é o que a Unreal faz com *Large World Coordinates* |
| Grade de células com streaming por anéis (estilo *World Partition*) | só carrega o que está perto; a mesma célula serve ao servidor (AoI), ao editor e ao cliente |
| LOD de terreno contínuo até o horizonte (CDLOD ou clipmaps, escolher no marco 8) | o terreno é o que se vê a quilômetros |
| LOD de malha **gerado offline** pelo cooker, mais **HLOD por célula** e impostores para árvores | longe, muitos objetos viram poucos draws; é o ganho principal do HLOD da Unreal |
| Culling na GPU com draws indiretos, depois de medir | escala para dezenas de milhares de instâncias; validar o suporte no Metal cedo |
| LOD por clusters no estilo *Nanite*: **pesquisa, não compromisso** | projeto de pesquisa em si; depende de recursos de GPU que variam por backend, inclusive no Metal. Só entra se a cena de estresse mostrar que HLOD e LOD de malha não bastam |
| Zoom da câmera como parâmetro de LOD (distância máxima limitada) | o jogo nunca precisa do pior caso de distância |

### Mapas, conteúdo e dados

| Decisão | Motivo |
|---|---|
| Um formato de **mapa** só: grade de células versionadas. O overworld faz streaming; mapas avulsos (dungeons, interiores) carregam inteiros | um único formato, um único editor e um único exportador para o servidor |
| Itens e mapa como **dados**, nunca código gerado | lição do roseonline-like (ItemDefinitions.java gerado por script) |
| glTF só como formato de autoria; o jogo carrega um formato **cozinhado** (com LODs já gerados) | glTF para troca, formato otimizado para carregar rápido |
| Editor dentro do próprio cliente (`egui`) | evita um editor separado; mapa em células é só dados |
| Conteúdo original | os assets do ROSE têm direitos autorais |

### Jogabilidade e apresentação

| Decisão | Motivo |
|---|---|
| Servidor autoritativo, AoI por células | o custo do servidor cresce quadraticamente sem AoI |
| Movimento enviado como intenção, não posição | anti-cheat e reconciliação |
| Controle estilo ROSE: clicar no chão para andar, arrastar para girar a câmera (separando clique de arrasto), scroll para zoom, clicar no alvo | é o jogo de referência; o projeto antigo já validou esse fluxo |
| **Chase camera**: segue o personagem (mirando a cabeça), nunca fica abaixo do chão e se aproxima quando o terreno fica no caminho | igual ao `CollidableChaseCamera` do roseonline-like, mas consultando a altura do terreno direto em vez de lançar raios contra a malha |
| Efeitos de skill como dados (timeline de emissores, malhas, luz, som), partículas na GPU | GLB não é o formato certo para efeitos; partículas na CPU foram um gargalo no projeto antigo |
| Visual estilizado: forward rendering, sombras em poucas cascatas, sem iluminação global, céu e névoa atmosféricos | cabe no esforço de uma pessoa e no orçamento; é o caminho visual de BotW |
| Cores em RGB linear no código; a surface sRGB converte na saída | iluminação só soma e multiplica certo em espaço linear |
| Depth `Depth32Float` transitório | precisão máxima, pronto para reversed-Z; em GPU Apple fica só na memória do tile |

## 3. Arquitetura

### Crates

| Crate | Papel | Estado |
|---|---|---|
| `protocol` (`rol-protocol`) | mensagens cliente/servidor; sem rede, sem render, sem regras | esqueleto |
| `client` (`rol-client`) | janela, renderer, input, câmera, UI | marco 2 |
| `world` | formato de mapa e célula, alturas, consulta `altura(x, z)`, streaming (sem GPU) | previsto (marco 5) |
| `sim` | regras compartilhadas: movimento com passo fixo, combate, skills | previsto (marco 6) |
| `assets` | cooker (glTF para formato do jogo, LODs, HLOD), registro por id | previsto (marco 9) |
| `server` | simulação autoritativa, espaços, AoI, persistência | previsto (marco 12) |
| `editor` | modo de edição (`egui`) dentro do cliente | previsto (marco 18) |

**Regra de dependência:** `protocol`, `sim`, `world`, `assets` e `server` nunca dependem do renderer.
O servidor usa `sim`, `world` e `protocol`. Assim o crate de render pode ser trocado sem refazer o resto.

### Espaços, regiões e mapas avulsos

- Um **espaço** é uma simulação autoritativa sobre um mapa, com AoI por célula.
- **Região do overworld** = um espaço persistente sobre um mapa grande, com streaming no cliente.
- **Mapa avulso** (dungeon, interior, cidade fechada) = espaço pequeno, instanciado sob demanda ou
  compartilhado, carregado inteiro no cliente atrás de uma tela de loading.
- Transição = portal: o servidor transfere o jogador de espaço e o cliente mostra o loading.
- Fronteira entre regiões: escondida com uma passagem (desfiladeiro, ponte) ou um loading curto.

### Mundo e LOD

- **Célula**: o quadrado de mundo que é carregado, exportado e simulado como unidade (tamanho a
  decidir no marco 5; ponto de partida 256 m com 1 amostra de altura por metro).
- **Anéis de streaming**: perto, células completas; meio, LOD de malha e HLOD; longe, só terreno em
  baixa resolução, céu e névoa.
- **Terreno**: heightmap por célula, malha gerada com LOD contínuo, textura por mistura de camadas
  (grama, terra, pedra) pintadas num *splat map*.
- **Objetos**: cada malha chega do cooker com sua cadeia de LODs; cada célula tem um HLOD (todos os
  objetos estáticos fundidos e simplificados) para quando está longe; árvores distantes viram impostores.
- **Culling**: por frustum na CPU primeiro, na GPU depois; draws instanciados.
- O carregamento de células roda em outra thread e nunca trava o frame.

### Mapa (autoria e exportação)

Autorado só no formato do jogo, em células. A exportação gera, por célula, os dados leves do servidor:
alturas e colisão, navmesh, zonas, spawns, objetos interativos. Alterar uma área = re-exportar só
aquelas células, com versão. No começo o heightmap vem de geração procedural ou de ferramenta externa;
o editor próprio chega no marco 18.

### Itens

Tabela legível (JSON/RON/CSV ou SQLite) com id numérico estável, chave textual, slot, stats, durabilidade,
encaixes de gema, referência de visual e de ícone. O servidor lê a tabela sem conhecer caminhos de asset.
O cliente tem um registro de visual para malha. Validação automática: todo item tem malha, ícone e slot
válidos. Os visuais de equipado, solto no chão e ícone saem do mesmo registro.

### Personagens e animação

Esqueleto compartilhado por raça/gênero; corpo modular (cabeça, torso, mãos, pés) no mesmo esqueleto;
armas e escudos como malhas rígidas em sockets; animações em biblioteca separada com eventos autorados
(frame de acerto, som de passo) dentro do clipe. Skinning na GPU. Jogadores remotos com LOD de malha e
de animação, equipamento fundido em um mesh com atlas.

### Efeitos e orçamento

Orçamento global por frame (emissores, partículas, luzes) com prioridade: o próprio jogador, o alvo,
o grupo, os outros. Cada efeito com variantes de LOD (alta, baixa, desligado). O custo real é o overdraw
de quads transparentes grandes. AoE no chão como decal. Na rede, um efeito é um evento compacto
(id da skill, origem, alvo); um AoE em 30 alvos é um evento, não 30.

### Interface do jogo

HUD (vida, mana, barra de skills), janelas no estilo ROSE (inventário, livro de skills, personagem,
loja), nomes sobre as cabeças e números de dano. Tecnologia a decidir antes do marco 14 (seção 5).

### Testes automatizados

Testar em camadas, conforme o que precisa de GPU. A maior parte não precisa.

| O que | Como | GPU? |
|---|---|---|
| Regras do jogo (movimento, dano, skills, inventário) | testes unitários em `sim` | não |
| Protocolo | ida e volta (serializar e desserializar) e fuzzing do decodificador | não |
| Mundo e células | testes em `world`: carregar célula, `altura(x, z)`, versão do formato | não |
| Cooker | LODs com menos triângulos que o original, limites de erro, formato de saída versionado | não |
| Servidor | bots (clientes sem janela) que conectam, andam e atacam; asserções sobre o estado | não |
| Shaders | validar o WGSL com `naga` num teste, sem abrir janela | não |
| Renderer | desenhar numa textura fora da tela, ler os pixels e comparar com imagem de referência (golden image) com tolerância | sim |
| Performance | a cena de estresse sem janela, medindo ms por frame contra o orçamento | sim |

Regras:
- `cargo test` deve passar sempre antes de fechar um marco.
- Passo de tempo fixo e números aleatórios com semente na simulação, para ser determinística.
- Gravar entradas de uma partida e reproduzi-las em teste (replay) para pegar bugs de combate.
- Testes de propriedade (por exemplo com `proptest`) para invariantes: dano nunca deixa a vida negativa,
  jogador nunca atravessa parede.
- Bots de carga (200 a 500 clientes falsos) contra o servidor assim que ele existir.
- Golden images só para marcos estáveis do renderer (terreno, sombras), não para tudo.
- CI sem GPU: rasterizador por software (por exemplo Lavapipe no Linux) para os testes de renderer.

## 4. Roadmap

Uma sequência só, em fases. Cada marco termina em algo visível e com testes. O foco inicial é o renderer
e o mundo (pilares 1 e 2); a jogabilidade começa cedo com o personagem andando sozinho (marco 6) e
ganha rede na fase 3.

### Fase 1: fundamentos do renderer

- [x] **1. Janela e triângulo** (winit, wgpu, shader WGSL, pipeline, render pass)
- [x] **2. Malha com câmera, depth e luz simples** (buffers, uniforms, bind groups, matrizes; 15 testes sem GPU)
- [ ] 3. **Ferramentas de base**: desenho de debug (linhas, caixas, eixos), tempo por frame na tela
      (CPU e GPU), anti-aliasing (MSAA), reversed-Z e render relativo à câmera
- [ ] 4. **Texturas e materiais**: carregar imagem, sampler, mipmaps, sRGB, material como dado
- [ ] 5. **Terreno de uma célula**: heightmap para malha, normais pelas alturas, mistura de texturas;
      crate `world` com `altura(x, z)`; raio do mouse até o chão
- [ ] 6. **Andar no terreno**: crate `sim` com passo fixo, uma cápsula que anda até onde se clicou,
      chase camera estilo ROSE seguindo e sem atravessar o chão (primeira versão jogável, sem rede)

### Fase 2: mundo grande (BotW + LOD estilo Unreal)

- [ ] 7. **Streaming de células por anéis**: formato de célula versionado, carregamento em outra thread
- [ ] 8. **LOD do terreno até o horizonte** (CDLOD ou clipmaps) + **céu e névoa**
- [ ] 9. **Cooker de assets** (crate `assets`: glTF para formato do jogo, cadeia de LODs) + props
      instanciados com culling
- [ ] 10. **HLOD por célula, impostores e folhagem recortada** (alpha); a cena de estresse do mundo vira rotina
- [ ] 11. **Sombras em cascata**

### Fase 3: MMO mínimo (estilo ROSE)

- [ ] 12. **Rede**: protocolo com codec e transporte escolhidos + servidor mínimo + cliente-bot; dois
      jogadores se veem andando
- [ ] 13. **Movimento autoritativo** com predição no cliente e reconciliação + AoI por células
- [ ] 14. **Combate contra um monstro**: alvo por clique, auto-ataque, vida, morte, drop simples, IA básica;
      HUD, números de dano e círculo de seleção (decal)

### Fase 4: cara de jogo

- [ ] 15. **Personagem** com skinning na GPU, animação com eventos, equipamento em sockets
- [ ] 16. **Efeitos**: partículas na GPU com orçamento, HDR, tonemapping e bloom, decals de AoE
- [ ] 17. **Skills e itens**: conjuração, cooldown, efeito como evento compacto; tabela de itens,
      inventário, equipar mudando o visual

### Fase 5: conteúdo e mundo de MMO

- [ ] 18. **Editor** (`egui`): esculpir e pintar terreno, posicionar props e spawns, exportar células
- [ ] 19. **Mapas avulsos**: dungeon com portal e tela de loading, instância por grupo
- [ ] 20. **Persistência e login**
- [ ] 21. **Sistemas do ROSE**, cada um como marco próprio quando chegar a vez: NPC e loja, party, chat,
      quests, trade, classes (jobs), refino e gemas, elementos, clã
- [ ] 22. **Segunda região** e a transição entre regiões

### Pesquisa e polimento (quando a cena de estresse ou o jogo pedirem)

- LOD por clusters no estilo Nanite (só com motivo medido e suporte confirmado no Metal)
- Água com reflexo e ondas; grama densa com vento; ciclo de dia e noite; clima
- Níveis de qualidade gráfica; destaque do alvo selecionado (contorno)

## 5. Questões em aberto

| Questão | Quando decidir | Inclinação atual |
|---|---|---|
| Crate para ler imagens (texturas) | marco 4 | `image` ou `png`, a discutir |
| Tamanho da célula e resolução do heightmap | marco 5 | 256 m, 1 amostra por metro |
| Origem do primeiro heightmap | marco 5 | geração procedural (sem dependência) ou exportado de ferramenta externa |
| CDLOD ou clipmaps para o terreno | marco 8 | CDLOD (combina com células e culling por nó) |
| Simplificação de malha no cooker | marco 9 | `meshopt` (bindings do meshoptimizer), a discutir |
| Codec e transporte de rede | marco 12 | `postcard`; QUIC (`quinn`) ou TCP+UDP |
| ECS compartilhado entre cliente e servidor | marco 12 | `bevy_ecs` standalone ou `hecs` |
| Tecnologia da interface do jogo | antes do marco 14 | `egui` também para o jogo no começo (janelas arrastáveis são o forte dele), reavaliar depois |
| Persistência do servidor | marco 20 | SQLite para começar |
| Do BotW, entra algo além do mundo? (escalar, planar, física) | antes da fase 4 | só o mundo e o visual, até decisão em contrário |
| Estilo de arte e origem dos assets | antes do marco 15 | conteúdo original; pipeline Blender para glTF |
| Gatilho do plano B | sempre | se a fase 2 travar por semanas, trocar o crate de render por Bevy |

## 6. Lições do roseonline-like (`~/Dev/Repositories/roseonline-like`)

O projeto antigo carregava os formatos nativos do ROSE em runtime (ZMS/ZMD/ZMO/ZSC/DDS/EFT/PTL/STB).

**Evitar:**
- formato proprietário com loaders escritos à mão e colunas de tabela inferidas por engenharia reversa;
- conversão de eixo e escala em runtime (feita vértice a vértice no loader);
- CPU skinning como solução definitiva;
- partículas simuladas na CPU, com uma malha por emissor e reescrita de buffers todo frame;
- dezenas de milhares de arquivos soltos versionados (inclusive dados que o jogo nem usa);
- itens como código gerado por script a partir de colunas numeradas;
- construir o jogo sobre assets de terceiros.

**Reaproveitar como ideia:**
- servidor só conhece ids opacos (`visualId`, `iconId`), nunca caminhos de asset;
- cada mapa como processo independente (generalizado aqui em "espaços");
- eventos autorados dentro dos clipes de animação (frame de acerto);
- sockets de equipamento (mão, costas, cabeça) em ossos nomeados;
- efeitos descritos como dados (timeline de emissores), com cache e carregamento sob demanda;
- chase camera que se aproxima quando o terreno fica no caminho e nunca entra no chão
  (`client/.../camera/CollidableChaseCamera.java`);
- separar clique de arrasto com limite em pixels (`DragClickGuard`).

**Onde olhar quando precisar de regras de jogo:**
`docs/architecture/server.md`, `docs/plans/skill-system.md`, `docs/reference/combat-units.md`,
`docs/ROADMAP.md` (lista de sistemas do ROSE ainda pendentes), `docs/guides/rose-assets.md`
(só como referência de design).

## 7. Ambiente

- Onde trabalhar: implementação em ciclo (compilar, rodar, testar, corrigir) é muito melhor no **Claude Code**
  no terminal do Mac, dentro desta pasta, porque ele roda `cargo` direto. O chat do Claude é melhor para
  explicações com visuais, decisões de design e pesquisa. O `CLAUDE.md` vale nos dois.
- Mac Apple Silicon (M1 Pro); Rust via `brew install rustup` (keg-only), `rustup default stable`;
  PATH em `~/.zprofile`; rustc e cargo 1.100.1.
- Versões fixadas: `wgpu 31` (31.0.1), `winit 0.30` (0.30.13), `glam 0.34` (0.34.3), `bytemuck 1` (1.25.2),
  `naga 31` (31.0.1, só em testes).
- Rodar: `cargo check`, `cargo test` e `cargo run -p rol-client`; logs com `RUST_LOG=debug`.
- Material de estudo: `docs/vertice-matriz.html` (página interativa de vértice × matriz).
- Repositório: `git@github.com:daviarimateia93/rol-v2.git` (SSH), branch `main`.
