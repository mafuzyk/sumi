# Sumi 0.1.5 — Matriz Definitiva de Paridade Funcional (Referência: ibisPaint)

Auditoria reconciliada contra o código-fonte real do Sumi em `186247e` (`crates/engine`, `crates/core`, `crates/gpu`, `desktop`, `plugins/`).

Legenda de disponibilidade:
- **nativo**: implementado no core/engine/desktop e acessível ao usuário.
- **plugin**: provido por plugin bundled em `plugins/`.
- **parcial**: existe base/primitiva ou comportamento incompleto frente à referência.
- **ausente**: inexistente no código atual.

Legenda de decisão:
- **implementar (0.1.5)** / **aprimorar (0.1.5)**: escopo ativo desta fase.
- **implementar (0.1.6)** / **aprimorar (0.1.6)**: reservado para Composição & Filtros.
- **postergar (0.1.8+ / 0.2.0)**: reservado para Brush Engine/Creator ou Sumi Mobile.
- **manter**: paridade funcional já satisfeita.
- **excluir**: fora de escopo (social/comercial/online).

---

## 1. Réguas, Guias e Simetria

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| Grade 2D | Grade ortogonal com espaçamento em px/mm/cm/in, rotação e assist | `crates/engine/src/guide.rs` (`GuideKind::Grid`), `crates/core/src/guide.rs`, `desktop/src/guide_editor.rs` | nativo | `guide::tests::grids_cross_the_canvas_in_their_spacing` | Alta | Nenhuma | manter |
| Grade Isométrica | Grade 30°/90°/150° com assist | `GuideKind::Isometric` | nativo | `guide::tests::assisted_strokes_keep_to_the_guide` | Alta | Nenhuma | manter |
| Perspectiva 1/2/3 pontos | Pontos de fuga móveis, linha do horizonte e raios assistidos | `GuideKind::Perspective` | nativo | `guide::tests::perspective_rays_fan_24_each_way_and_cross_the_canvas` | Alta | Nenhuma | manter |
| Simetria Vertical / Horizontal / Quadrante | Replicação espelhada ou rotacional em 1 ou 2 eixos | `GuideKind::Symmetry` (`Vertical`, `Horizontal`, `Quadrant`) | nativo | `guide::tests::symmetry_mirrors_and_turns` | Alta | Nenhuma | manter |
| Simetria Radial & Caleidoscópio | N segmentos configuráveis, modo espelhado (caleidoscópio) vs rotacional | `SymmetryKind::Radial`, `rotational`, `symmetry_segments` (2..=32), `desktop/src/guide_editor.rs` | nativo (0.1.5) | `guide::tests::radial_symmetry_makes_as_many_parts_as_asked_for`, `core::guide::tests::advanced_rulers_constrain_stylus_and_touch_under_rotated_view_and_lock` | Alta | `Guide`, `guide_editor.rs` | **implementado (0.1.5)** — contagem nativa (2–32) e distinção Caleidoscópio vs Rotacional no editor |
| Régua Reta Posicionável | Régua livre com alças de posição/ângulo, snap 15°, bloqueio e desenho ao longo da borda mantendo dinâmica | `GuideKind::StraightRuler`, `Guide::constrain`, `GuideType::StraightRuler`, `desktop/src/guide_editor.rs` | nativo (0.1.5) | `engine::guide::tests::advanced_rulers_constrain_without_singularities_and_radial_does_not_replicate` | Alta | `Guide`, `State::assisted` | **implementado (0.1.5)** |
| Régua Circular | Círculo posicionável com alça de raio, desenho restrito à circunferência (ou concêntrico) mantendo pressão/tilt | `GuideKind::CircularRuler`, `Guide::constrain`, `drag_guide_radius_x` | nativo (0.1.5) | `core::guide::tests::advanced_rulers_constrain_stylus_and_touch_under_rotated_view_and_lock` | Alta | `Guide`, `State::assisted` | **implementado (0.1.5)** |
| Régua Elíptica | Elipse com posição, 2 raios (rx, ry) e rotação; traço restrito com tangente/curvatura reais | `GuideKind::EllipticalRuler`, `Guide::constrain`, `drag_guide_radius_x`/`y` | nativo (0.1.5) | `engine::guide::tests::advanced_rulers_constrain_without_singularities_and_radial_does_not_replicate` | Alta | `Guide`, `State::assisted` | **implementado (0.1.5)** |
| Régua Radial (linhas convergentes) | Restringe traços a raios convergindo para um centro (linhas de foco/velocidade) SEM replicar traços | `GuideKind::RadialRuler`, `Guide::constrain` (`copies()` vazio) | nativo (0.1.5) | `engine::guide::tests::advanced_rulers_constrain_without_singularities_and_radial_does_not_replicate` | Alta | `Guide`, `State::assisted` | **implementado (0.1.5)** |
| Régua de Repetição (Array) | Divisões paralelas/grade de repetição com replicação/alinhamento de traços | `GuideKind::ArrayRuler`, `Guide::copies`, `set_guide_repeat_count` | nativo (0.1.5) | `engine::guide::tests::advanced_rulers_constrain_without_singularities_and_radial_does_not_replicate` | Média-Alta | `Guide`, `mirrored` | **implementado (0.1.5)** |
| Régua de Repetição em Perspectiva | Subdivisões em perspectiva (encurtamento progressivo em direção a um ponto de fuga) com assist | `GuideKind::PerspectiveArrayRuler`, `perspective_array_vanishing` | nativo (0.1.5) | `core::guide::tests::advanced_rulers_constrain_stylus_and_touch_under_rotated_view_and_lock` | Média-Alta | `Guide`, `GuideKind::Perspective` | **implementado (0.1.5)** |
| Bloqueio e Snap de Réguas | Travar régua contra arraste acidental e snapping de ângulo (15°) | `Guide.locked`, `Guide.snap_angle`, `set_guide_locked`, `set_guide_snap_angle`, Shift snap | nativo (0.1.5) | `core::guide::tests::advanced_rulers_constrain_stylus_and_touch_under_rotated_view_and_lock`, `pre_015_guide_json_deserializes_with_defaults` | Alta | `Guide`, `guide_editor.rs` | **implementado (0.1.5)** |

---

## 2. Formas Geométricas e Estabilização

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| QuickShape (hold-to-snap) | Reconhecimento automático ao segurar o traço + edição de nós | `crates/engine/src/quickshape.rs`, `crates/core/src/quickshape.rs` | nativo | `quickshape` tests em `engine` e `core` | Alta | Nenhuma | manter |
| Ferramenta dedicada de Formas (Linha/Polilinha, Bézier, Círculo/Elipse, Retângulo c/ raio de canto, Triângulo, Polígono Regular, Estrela, Seta) | Construção direta por arraste/cliques sem hold, contorno pelo pincel ativo + preenchimento sólido/gradiente, preview ao vivo, alças editáveis, undo atômico | `crates/engine/src/shape_tool.rs`, `crates/core/src/shape_tool.rs`, `desktop/src/shape_tool.rs`, `RailTool::Shape` | nativo (0.1.5) | `engine::shape_tool::tests::*`, `core::shape_tool::tests::*`, `desktop::shape_tool::tests::*` | Alta | `quickshape.rs`, `selection.rs`, `tool_rail.rs`, `ui.rs` | **implementado (0.1.5)** |
| Estabilizador / Streamline / Forçar Fade | Suavização de traço e afinamento de pontas | `crates/engine/src/stroke.rs`, `crates/core/src/studio.rs` | nativo | `stroke` & `brush_parity` tests | Alta | Nenhuma | manter (revisão profunda na 0.1.8) |
| Desenho Contínuo / Curva Bézier dedicada | Pontos âncora com alças suaves/quebradas/canto | `GeometricShapeKind::Bezier`, `quickshape::ShapeKind::Curve` | nativo (0.1.5) | `engine::shape_tool::tests::bezier_handles_move_smoothly_and_anchor_carries_controls` | Alta | Ferramenta de Formas 0.1.5 | **implementado (0.1.5)** |

---

## 3. Preenchimento (Bucket, Laço e Envoltório)

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| Balde de Tinta (Bucket / ColorDrop) | Flood conectado com tolerância ajustável, preview ao vivo, undo atômico | `crates/engine/src/fill.rs`, `crates/core/src/pour.rs` | nativo | `fill::tests`, `pour` tests | Alta | Nenhuma | manter |
| Fechar Lacunas (Close Gap) | Fecha aberturas no lineart antes do flood | `Flood::mask_closed` (`close_gap_px`), `PourOptions` | nativo (corrigido na 0.1.4) | `close_gap_fills_interior_when_clicking_near_a_wall` | Alta | Nenhuma | manter + ampliar fixtures na 0.1.5 |
| Expandir / Contrair preenchimento | Expande/contrai máscara do balde em pixels | `fill::adjust_mask_area` (`expand_px`) | nativo | `fill::tests` | Alta | Nenhuma | manter |
| Fonte de Referência (Ativa / Referência / Todas) | Seleciona qual camada define fronteiras do preenchimento | `PourSource::{ActiveOrReference, ActiveOnly, AllLayers}` | nativo | `pour` tests | Alta | Nenhuma | manter |
| Lasso Fill / Lasso Erase | Desenha polígono livre e preenche/apaga diretamente | `CanvasSession::lasso_paint`, `tool_rail.rs` | nativo | `tests::alpha_locked_lasso_fill_keeps_premultiplied_colours_inside_their_alpha` | Alta | Nenhuma | manter |
| **Surrounding Fill / Surrounding Erase** (Preenchimento Envolvente) | Envolve uma região com laço; restringe análise ao bbox da envoltória e preenche/apaga **apenas regiões fechadas pelo lineart inteiramente contidas dentro do laço** (sem vazar para fora nem pintar sobre a linha aberta) | `fill::surrounding_mask`, `CanvasSession::surrounding_paint`, `LassoAction::SurroundingFill`/`Erase`, `desktop/src/selection.rs` & `tool_rail.rs` | nativo (0.1.5) | `engine::fill::tests::surrounding_mask_fills_closed_islands_ignores_open_lineart_and_closes_gaps`, `core::pour::tests::surrounding_fill_erase_and_global_color_range_work_end_to_end` | Alta | `fill.rs`, `pour.rs`, `selection.rs` | **implementado (0.1.5)** |
| Gradiente (Linear / Radial) | Preenchimento por gradiente respeitando seleção, máscara e alpha lock | `CanvasSession::gradient_fill` (`crates/core/src/tests.rs`) | nativo | `a_gradient_*` tests | Alta | Nenhuma | manter + integrar em Formas 0.1.5 |

---

## 4. Seleção e Precisão

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| Seleção Retangular, Elíptica, Laço Livre, Polilinha | Formas de seleção com Add/Remove, antialiasing | `crates/engine/src/selection.rs`, `crates/core/src/selection.rs`, `desktop/src/selection.rs` | nativo | `selection::tests`, `desktop::selection::tests` | Alta | Nenhuma | manter |
| Varinha Mágica (Flood conectado) | Seleção por cor conectada com tolerância e referência | `CanvasSession::select_by_colour` (`ColourFlood`) | nativo | `an_automatic_selection_reads_the_reference_layer_as_colordrop_does` | Alta | Nenhuma | manter |
| **Seleção Global por Intervalo de Cor** (não-contígua) | Seleciona todos os pixels da camada/referência dentro da tolerância em todo o canvas, sem exigir conectividade | `ColourFlood::mask_global`, `CanvasSession::select_by_colour_mode`, `set_touch_colour_contiguous`, toggle `Contiguous`/`All Colors` em `desktop/src/selection.rs` | nativo (0.1.5) | `engine::selection::tests::colour_flood_global_selects_disconnected_matching_islands`, `core::pour::tests::surrounding_fill_erase_and_global_color_range_work_end_to_end` | Alta | `engine/selection.rs`, `core/selection.rs`, `desktop/selection.rs` | **implementado (0.1.5)** |
| Inverter, Expandir/Contrair, Feather, Limpar, Salvar/Carregar Seleção | Operações de refino de máscara de seleção com undo | `select_invert`, `select_expand_contract`, `select_feather`, `save_selection` | nativo | `expanding_and_contracting_a_selection_is_one_undo_step_each` | Alta | Nenhuma | manter |
| Camada de Seleção (pintar/apagar seleção com pincel) | Pintar/editar máscara de seleção diretamente | Máscaras de camada e seleção salva são mecanismos distintos | ausente | `crates/core/src/selection.rs` | Média-Alta | Semântica de seleção e máscaras | Adiada; uma máscara de camada afeta a composição, não a região de edição |

---

## 5. Ferramentas de Pintura, Edição e Texto

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| Pincel / Borracha / Borrar (Smudge) | Pintura, apagamento e mistura úmida com pressão/tilt | `ToolKind::{Paint, Smudge, Erase}`, `crates/gpu/src/canvas.rs` | nativo | `brush_parity`, `gpu/tests/canvas.rs` | Crítica | Nenhuma | manter (evolução profunda na 0.1.8/0.1.9) |
| **Blur Brush** (Pincel de Desfoque) | Pintar desfoque localizado diretamente no traço | `RailTool::BlurBrush` → `Adjustment::GaussianBlur` + `adjustment_pencil(true)` | nativo (0.1.5) | `an_adjustment_painted_on_and_clone`, `tool_rail_renders_all_slots_without_panicking` | Alta | `adjust.rs`, `tool_rail.rs` | **implementado (0.1.5)** — acesso direto 1-clique no Tool Rail preservando undo/seleção/alpha lock |
| Liquify (Empurrar, Expandir, Contrair, Girar) | Distorção interativa por pincel com momentum e reconstrução | `crates/core/src/liquify.rs`, `desktop/src/liquify.rs` | nativo | `liquify_*` tests | Alta | Nenhuma | manter |
| Clone Stamp | Carimbo de clonagem com ponto de origem | `CanvasSession::clone_begin`, `clone_source` | nativo | `an_adjustment_painted_on_and_clone` | Média | Nenhuma | manter |
| Conta-gotas (Eyedropper) | Amostragem de cor com lupa, camada ativa ou composta | `crates/core/src/pick.rs`, plugin `eyedropper-layer` | nativo + plugin | `pick` tests | Crítica | Nenhuma | manter |
| Texto (Horizontal / Vertical, fontes importadas, contorno) | Edição de texto com wrapping e renderização vetorial | `crates/core/src/text.rs`, `text_draw.rs`, `desktop/src/text.rs` | nativo | `every_letter_drawn_falls_within_where_the_text_reaches` | Alta | Nenhuma | manter |
| Quadros de Mangá / Divisão de Painéis (Frame Divider) | Criação de painéis de quadrinhos, gutters e retículas | `crates/core/src/comic.rs`, `desktop/src/comic.rs` | nativo | `comic` tests | Alta | Nenhuma | manter |
| Transformação (Livre, Uniforme, Distorcer, Warp / Malha) | Transformação interativa com snapping, numérica e interpolação | `crates/core/src/transform.rs`, `desktop/src/transform.rs`, `transform_numeric.rs` | nativo | `transform` tests | Crítica | Nenhuma | manter |
| Vetores editáveis | Camadas vetoriais editáveis com export SVG | Plugin `plugins/vector-layers` | plugin | `an_artwork_with_a_vector_layer_exports_to_the_package_format_as_pixels_and_opens` | Média-Alta | Auditoria 0.1.6 | **aprimorar (0.1.6)** |

---

## 6. Camadas, Composição e Filtros (escopo 0.1.6)

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| Camadas, Grupos, Máscaras, Clipping, Alpha Lock, 29 Blend Modes | Árvore de camadas completa com modos Glow | `crates/engine/src/document.rs`, `crates/gpu/src/canvas.rs` | nativo | `gpu/tests/layers.rs` (33/33) | Crítica | Nenhuma | manter + auditar na 0.1.6 |
| Camadas de Ajuste não-destrutivas | Ajustes persistentes editáveis com máscara/clipping/escopo | `LayerType::Adjustment`, `CanvasSession::set_layer_adjustment` | nativo (0.1.6) | [Auditoria e testes do compositor](AUDIT-0.1.6-COMPOSITOR-FILTERS.md) | Crítica | Compositor + `.sumi` | manter |
| Filtros existentes (HSB, Color Balance, Curves, Gradient Map, Gaussian/Motion/Perspective Blur, Noise, Sharpen, Bloom, Glitch, Halftone, Chromatic Aberration + plugins `outline`, `extract-lines`, `posterise`, `paper-texture`) | Ajustes em GPU com preview e cancelamento | `crates/core/src/adjust.rs`, `plugin_filter.rs`, `plugins/` | nativo + plugin | `adjust`, `plugin_filter` tests | Alta | Contrato unificado 0.1.6 | manter + unificar na 0.1.6 |
| Levels, Brightness/Contrast, Grayscale, Drop Shadow/Outer Glow, Mosaic e Focus Lines | Filtros de acabamento e linhas de foco/velocidade para mangá | `crates/core/src/adjust_menu.rs`, contrato compartilhado de filtros | nativo (0.1.6) | [Catálogo e testes](AUDIT-0.1.6-COMPOSITOR-FILTERS.md) | Alta | Contrato de filtros 0.1.6 | manter |

---

## 7. Animação, Timelapse e Recursos Sociais/Comerciais

| Item (ibisPaint) | Comportamento esperado | Arquivo / API no Sumi | Disponibilidade | Evidência / Teste | Relevância | Dependências | Decisão |
|---|---|---|---|---|---|---|---|
| Animation Assist (onion skin, playback, export GIF/MP4/PNG) | Animação quadro-a-quadro com onion skin | `crates/core/src/animation.rs`, `desktop/src/animation.rs`, `animated_export.rs` | nativo | `animation_assist_shows_onion_skins_and_plays` | Alta | Nenhuma | manter |
| Gravação e exportação de Time-lapse | Gravação automática de traços + replay + export MP4 | `crates/core/src/timelapse.rs`, `desktop/src/timelapse.rs` | nativo | `timelapse::tests` | Alta | Nenhuma | manter |
| Import/Export (`.sumi`, `.psd`, `.clip`, `.kra`, `.procreate`, PNG/JPEG/TIFF/PDF/SVG) | Interoperabilidade de arquivos | `crates/engine`, `crates/sumi-clip`, `crates/core/src/project.rs` | nativo | `sumi-clip` (60/60), `engine` (483/483), `legacy_package` | Alta | Nenhuma | manter |
| Comunidade online, nuvem proprietária, loja de materiais, anúncios, assinatura Prime | Recursos sociais/comerciais do ibisPaint | — | ausente | N/A | Nenhuma (fora de escopo do Sumi) | — | **excluir** |

---

## Resumo do Escopo Confirmado para 0.1.5

1. **Réguas avançadas (`Guide` + `GuideEditor` + `ui.rs`)**:
   - `StraightRuler` (reta posicionável), `CircularRuler` (circular), `EllipticalRuler` (elíptica), `RadialRuler` (radial convergente — distinta de simetria radial), `ArrayRuler` (repetição paralela) e `PerspectiveArrayRuler` (repetição em perspectiva).
   - Alças de posição, rotação e escala (raios rx/ry), snapping 15° (Shift), bloqueio (`locked`), opacidade/visibilidade, contagem nativa de segmentos da simetria radial (2–32) com distinção clara Caleidoscópio vs Rotacional.
   - Restrição geométrica contínua preservando pressão, inclinação, rotação, textura e distância real do pincel (incluindo canvas rotacionado/espelhado/zoom).
2. **Ferramenta dedicada de Formas Geométricas (`crates/engine/src/shape_tool.rs` + `crates/core/src/shape_tool.rs` + `desktop/src/shape_tool.rs`)**:
   - 8 primitivas: Linha/Polilinha, Curva Bézier, Círculo/Elipse, Retângulo (com raio de canto), Triângulo, Polígono Regular (lados configuráveis), Estrela (pontas e raio interno), Seta (comprimento e proporções).
   - Contorno pelo pincel ativo + preenchimento sólido e gradiente, preview ao vivo, edição de alças antes da confirmação, confirmação/cancelamento e undo atômico; respeito a máscara, seleção e alpha lock.
3. **Preenchimento avançado (`crates/engine/src/fill.rs` + `crates/core/src/pour.rs`)**:
   - **Surrounding Fill / Surrounding Erase** com varredura restrita estritamente ao bbox da envoltória, respeitando `close_gap_px`, `expand_px`, `threshold`, `PourSource`, seleção e alpha lock.
   - Fixtures e testes para lineart aberto/fechado, linhas anti-aliased, camadas transparentes, ilhas e furos.
4. **Seleção e precisão (`crates/engine/src/selection.rs` + `crates/core/src/selection.rs` + `desktop/src/selection.rs`)**:
   - Modo **Global Color Range** (não-contíguo) ao lado do flood conectado na Varinha Mágica / Seleção Automática.
   - Acesso direto ao **Blur Brush** (ajuste pintável de Gaussian Blur) no Tool Rail sem duplicar pipeline.
5. **Integração limpa na UI (`desktop/src/tool_rail.rs`, `guide_editor.rs`, `selection.rs`, `ui.rs`, `input.rs`)**:
   - Tudo acessível e testado via mouse, caneta e toque simulado, sem antecipar o redesign integral da 0.1.7.
